use super::material::shader_view_dimension;
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, VecDeque},
};
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::scene_effect::ShaderTextureKinds;

use xrack_runtime::{
    Color, Node, RecordValue, Value,
    scene_effect::{
        BufferSampling, BufferSource, CAPTURE_CAMERA_BINDING, CaptureAttachment, Chain, DepthInput,
        EFFECT_CAMERA_BINDING, EFFECT_UNIFORMS_BINDING, Input, MAX_BUFFERS, OutputFormat,
        SURFACE_BINDING, SURFACE_CAMERA_BINDING, buffer_bindings, effect_uniform_fields,
        has_effect_vertex, needs_capture_position, needs_effect_camera, needs_effect_clock,
        needs_surface, shader, source_is_valid,
    },
    scene3d::{SceneCamera, TextureFilter, linear_color},
    shader_uniforms::{ShaderUniformField, pack_uniforms},
};

use crate::GpuPaintContext;
use crate::render_feature::CompiledRun;

#[cfg(all(xrg_experiment, xrg_live))]
mod graph;
mod inputs;
mod local;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod test_support;
mod tune;
#[cfg(not(target_arch = "wasm32"))]
mod warm;

use super::{
    Attachment, DEPTH_FORMAT, HDR_FORMAT, append_floats, attachment_view, buffer,
    color_capture::{CaptureProjection, CaptureViews, SharedProjectionBuffers, capture_view},
    depth_of_field::FocusDepth,
    effect_history::{EffectClock, EffectClocks, History, Owner},
    item_textures::{ItemTextureView, sampled_item},
    material::{SharedImages, address, filter},
    postprocess::DisplayLeases,
};

#[derive(Clone, Copy)]
struct EffectSettings<'a> {
    source: &'a str,
    strength: f32,
    depth: bool,
    surface: bool,
    scale: f64,
    parameters: [f32; 3],
    uniforms: Option<&'a RecordValue>,
    format: OutputFormat,
}

impl<'a> EffectSettings<'a> {
    fn from_pass(pass: &'a xrack_runtime::scene_effect::Pass) -> Self {
        EffectSettings {
            source: &pass.source,
            strength: pass.strength,
            depth: pass.depth,
            surface: needs_surface(&pass.source),
            scale: pass.scale,
            parameters: pass.parameters,
            uniforms: pass.uniforms.as_ref(),
            format: pass.format,
        }
    }

    fn from_node(node: &'a Node) -> Option<Self> {
        let source = node.text("scene-effect")?;
        let strength = node
            .float("scene-effect-strength")
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        (source_is_valid(source) && strength > 0.0).then_some(Self {
            source,
            strength,
            depth: node.boolean("scene-effect-depth", false),
            surface: needs_surface(source),
            scale: 1.0,
            parameters: [0.0; 3],
            uniforms: match node.properties.get("scene-effect-uniforms") {
                Some(Value::Record(values)) => Some(values),
                _ => None,
            },
            format: OutputFormat::default(),
        })
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct EffectList<'a> {
    pub(super) revision: Option<u64>,
    single: Option<EffectSettings<'a>>,
    chain: Option<&'a Chain>,
    compiled: Option<&'a crate::render_feature::CompiledEffects>,
    #[cfg(all(xrg_experiment, xrg_live))]
    feature: bool,
}

impl<'a> EffectList<'a> {
    pub(super) fn from_chain(chain: &'a Chain) -> Self {
        Self {
            chain: Some(chain),
            ..Default::default()
        }
    }

    pub(super) fn from_feature(feature: &'a crate::RenderFeature) -> Self {
        let chain = feature.image_chain().map(|c| c.as_ref());
        let compiled = feature.compiled().filter(|p| {
            // If no specialization matches, the live compiler can prove a
            // new footprint and reuse its normal parameter-keyed cache.
            !crate::RenderOptimizer::live_available()
                || crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native
                || p.runs.is_empty()
                || chain.is_some_and(|c| p.runs.iter().any(|r| r.matches(c)))
        });
        Self {
            revision: None,
            #[cfg(all(xrg_experiment, xrg_live))]
            feature: true,
            chain,
            compiled,
            single: None,
        }
    }

    pub fn from_node(node: &'a Node) -> Self {
        if let Some(Value::SceneEffects(chain)) = node.properties.get("scene-effects") {
            return Self::from_chain(chain);
        }
        Self {
            single: EffectSettings::from_node(node),
            ..Default::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.single.is_none() && self.chain.is_none_or(|chain| chain.passes().is_empty())
    }

    pub fn needs_depth(&self) -> bool {
        self.passes().any(|pass| pass.depth && !pass.surface)
    }

    pub fn needs_surface(&self) -> bool {
        self.passes().any(|pass| pass.surface)
    }

    fn uses_clock(&self) -> bool {
        self.passes().any(|pass| needs_effect_clock(pass.source))
    }

    fn passes(&self) -> impl Iterator<Item = EffectSettings<'a>> {
        self.single.into_iter().chain(
            self.chain
                .into_iter()
                .flat_map(|chain| chain.passes().iter())
                .map(EffectSettings::from_pass),
        )
    }
}

const MAX_PIPELINES: usize = 8;
const RETAINED_TARGETS: usize = 4;

pub(super) fn effect_size(view: [u32; 2], scale: f64) -> [u32; 2] {
    view.map(|side| (f64::from(side) * scale).ceil().max(1.0) as u32)
}

const OPTIONAL_OUTPUT_FORMATS: [(wgpu::TextureFormat, wgpu::TextureFormat); 4] = [
    (wgpu::TextureFormat::R16Unorm, wgpu::TextureFormat::R8Unorm),
    (wgpu::TextureFormat::R32Float, wgpu::TextureFormat::R16Float),
    (
        wgpu::TextureFormat::Rg32Float,
        wgpu::TextureFormat::Rg16Float,
    ),
    (wgpu::TextureFormat::Rgba32Float, HDR_FORMAT),
];

/// All consumers agree on the effective storage format. Resolve optional
/// capabilities once per device, before building a capture or effect plan.
#[derive(Clone, Copy)]
pub(super) struct OutputFormats([wgpu::TextureFormatFeatureFlags; 4]);

impl Default for OutputFormats {
    fn default() -> Self {
        Self([wgpu::TextureFormatFeatureFlags::empty(); 4])
    }
}

impl OutputFormats {
    pub fn new(adapter: &wgpu::Adapter, features: wgpu::Features) -> Self {
        Self(OPTIONAL_OUTPUT_FORMATS.map(|(format, _)| {
            if !features.contains(format.required_features())
                || format != wgpu::TextureFormat::R16Unorm
                    && !features.contains(wgpu::Features::FLOAT32_FILTERABLE)
            {
                return wgpu::TextureFormatFeatureFlags::empty();
            }
            let caps =
                if features.contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
                    adapter.get_texture_format_features(format)
                } else {
                    format.guaranteed_format_features(features)
                };
            if caps.allowed_usages.contains(
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            ) {
                caps.flags
            } else {
                wgpu::TextureFormatFeatureFlags::empty()
            }
        }))
    }

    pub fn sampled(self, requested: OutputFormat) -> wgpu::TextureFormat {
        self.select(requested, wgpu::TextureFormatFeatureFlags::FILTERABLE)
    }

    pub fn blended(self, requested: OutputFormat) -> wgpu::TextureFormat {
        self.select(
            requested,
            wgpu::TextureFormatFeatureFlags::FILTERABLE
                | wgpu::TextureFormatFeatureFlags::BLENDABLE,
        )
    }

    fn select(
        self,
        requested: OutputFormat,
        flags: wgpu::TextureFormatFeatureFlags,
    ) -> wgpu::TextureFormat {
        let index = match requested {
            OutputFormat::R16 => 0,
            OutputFormat::R32Float => 1,
            OutputFormat::Rg32Float => 2,
            OutputFormat::Rgba32Float => 3,
            OutputFormat::R8 => return wgpu::TextureFormat::R8Unorm,
            OutputFormat::R16Float => return wgpu::TextureFormat::R16Float,
            OutputFormat::Rg8 => return wgpu::TextureFormat::Rg8Unorm,
            OutputFormat::Rg16Float => return wgpu::TextureFormat::Rg16Float,
            OutputFormat::Rgba8 => return wgpu::TextureFormat::Rgba8Unorm,
            OutputFormat::Rgba16Float => return HDR_FORMAT,
        };
        let (preferred, fallback) = OPTIONAL_OUTPUT_FORMATS[index];
        if self.0[index].contains(flags) {
            preferred
        } else {
            fallback
        }
    }
}

pub(super) fn texture_bytes(size: [u32; 2], format: wgpu::TextureFormat) -> u64 {
    size.map(u64::from).into_iter().product::<u64>()
        * u64::from(format.block_copy_size(None).unwrap_or(8))
}

pub(crate) fn has_history(node: &Node) -> bool {
    matches!(node.properties.get("scene-effects"), Some(Value::SceneEffects(chain))
        if !chain.history_writers().is_empty())
}

pub(crate) fn uses_clock(node: &Node) -> bool {
    EffectList::from_node(node).uses_clock()
}

#[derive(Default)]
pub(super) struct EffectStats {
    pub route: &'static str,
    pub passes: u64,
    pub pipelines: u64,
    pub pixels: u64,
    pub allocations: u64,
    pub history_allocations: u64,
    pub allocated_bytes: u64,
}

#[derive(Default)]
pub(super) struct Effects {
    trials: tune::Trials,
    #[cfg(not(target_arch = "wasm32"))]
    warming: Vec<warm::Job>,
    inputs: inputs::Inputs,
    local: local::Planner,
    pub formats: OutputFormats,
    pipelines: VecDeque<Pipeline>,
    kernels: VecDeque<OfflineKernel>,
    outputs: VecDeque<Attachment>,
    #[cfg(all(xrg_experiment, xrg_live))]
    graph: graph::Planner,
    samplers: HashMap<BufferSampling, wgpu::Sampler>,
    pub history: History,
    pub clocks: EffectClocks,
    pub images: SharedImages,
    pub projections: SharedProjectionBuffers,
    surface: Option<Attachment>,
    surface_depth: Option<Attachment>,
    ray_material: [Option<Attachment>; 2],
}

pub(super) struct EffectSurface {
    pub material: Option<[wgpu::TextureView; 2]>,
    pub view: wgpu::TextureView,
    pub depth: FocusDepth,
    inverse: wgpu::Buffer,
}

struct Pipeline {
    source: Box<str>,
    compiled: bool,
    depth: DepthInput,
    reverse_depth: bool,
    buffers: usize,
    nearest_buffers: u8,
    kinds: ShaderTextureKinds,
    format: wgpu::TextureFormat,
    program: Option<Program>,
}

struct Program {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    vertex_count: u32,
    uniforms: Vec<ShaderUniformField>,
}

struct PassInputs<'a> {
    compiled: Option<(&'a CompiledRun, &'a [xrack_runtime::scene_effect::Pass])>,
    #[cfg(all(xrg_experiment, xrg_live))]
    joined: Option<(&'a graph::Joined, &'a Chain)>,
    input: &'a wgpu::TextureView,
    original: &'a wgpu::TextureView,
    previous: &'a wgpu::TextureView,
    buffers: &'a [BufferTexture<'a>],
    retained: &'a BTreeMap<usize, (usize, Attachment)>,
    destination: Option<Attachment>,
    camera: Option<&'a wgpu::Buffer>,
    clock: EffectClock,
}

#[derive(Clone, Copy, Default)]
enum BufferEncoding {
    #[default]
    LinearPremultiplied = 0,
    Straight = 1,
    SrgbPremultiplied = 2,
}

struct BufferTexture<'a> {
    view: Option<Cow<'a, wgpu::TextureView>>,
    sampling: BufferSampling,
    encoding: BufferEncoding,
    nearest: bool,
    cube: bool,
    volume: bool,
    projection: Option<&'a CaptureProjection>,
}

impl Effects {
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(in crate::scene3d) fn benchmark_adaptation(&mut self, enabled: bool) {
        self.trials.enabled = enabled;
    }
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(in crate::scene3d) fn reference_selection(&mut self) {
        self.trials.reference = Some(Default::default());
    }
    // A postprocess source and a scratch image can have consecutive lives.
    // Transfer ownership rather than putting a view on two free lists.
    pub(super) fn take_hdr(
        &mut self,
        size: [u32; 2],
        leases: &DisplayLeases,
    ) -> Option<Attachment> {
        let index = self.outputs.iter().position(|a| {
            a.size == size && a.view.texture().format() == HDR_FORMAT && !leases.contains(&a.view)
        })?;
        let target = self.outputs.remove(index)?;
        self.inputs.release_view(&target.view);
        Some(target)
    }

    pub(super) fn recycle_hdr(&mut self, target: Attachment, leases: &DisplayLeases) {
        if self.outputs.len() < RETAINED_TARGETS
            && !leases.contains(&target.view)
            && target.view.texture().format() == HDR_FORMAT
        {
            self.outputs.push_back(target);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn scratch_bytes(&self, leases: &DisplayLeases) -> u64 {
        self.outputs
            .iter()
            .filter(|a| !leases.contains(&a.view))
            .map(|a| texture_bytes(a.size, a.view.texture().format()))
            .sum::<u64>()
            + self.inputs.bytes()
            + self.history.feature_bytes()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn trim_scratch(&mut self, leases: &DisplayLeases, limit: u64) -> u64 {
        self.inputs = Default::default();
        let mut used = self.history.trim_features(limit);
        self.outputs.retain(|a| {
            if leases.contains(&a.view) {
                return true;
            }
            let bytes = texture_bytes(a.size, a.view.texture().format());
            if bytes > limit.saturating_sub(used) {
                return false;
            }
            used += bytes;
            true
        });
        used
    }

    pub fn cached_pipelines(&self) -> usize {
        self.pipelines
            .iter()
            .filter(|entry| entry.program.is_some())
            .count()
            + self
                .kernels
                .iter()
                .filter(|entry| entry.pipeline.is_some())
                .count()
    }

    pub fn prepare_surface(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
        camera: SceneCamera,
        material: bool,
    ) -> Option<EffectSurface> {
        let inverse = camera.inverse_clip_rows()?;
        let view = Attachment::get(&mut self.surface, device, size, HDR_FORMAT, 1, true).clone();
        let depth = Attachment::get(&mut self.surface_depth, device, size, DEPTH_FORMAT, 1, true);
        let depth = FocusDepth {
            view: depth.clone(),
            camera,
            multisampled: false,
        };
        let mut bytes = Vec::with_capacity(80);
        append_floats(&mut bytes, inverse.into_iter().flatten());
        append_floats(&mut bytes, [camera.depth_clear(), 0.0, 0.0, 0.0]);
        let inverse = buffer(
            device,
            "XRack scene effect inverse clip",
            &bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        let material = material.then(|| {
            std::array::from_fn(|i| {
                Attachment::get(&mut self.ray_material[i], device, size, HDR_FORMAT, 1, true)
                    .clone()
            })
        });
        Some(EffectSurface {
            material,
            view,
            depth,
            inverse,
        })
    }

    pub fn render(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        original: &wgpu::TextureView,
        (depth, surface, camera): (
            Option<&FocusDepth>,
            Option<&EffectSurface>,
            Option<SceneCamera>,
        ),
        chain: &EffectList<'_>,
        owner: Option<Owner<'_>>,
        (queue, items, captures): (
            &wgpu::Queue,
            &BTreeMap<String, ItemTextureView>,
            Option<&CaptureViews>,
        ),
        (leases, final_target): (&DisplayLeases, Option<&Attachment>),
    ) -> (Option<Attachment>, EffectStats) {
        let mut last = None::<Attachment>;
        let mut stats = EffectStats::default();
        stats.route = "sequential";
        if chain.is_empty() {
            return (last, stats);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.collect_warm();
        let camera = chain
            .passes()
            .any(|pass| needs_effect_camera(pass.source))
            .then(|| effect_camera_buffer(ctx.device, camera));
        let clock = owner
            .filter(|_| chain.uses_clock())
            .map(|owner| (owner, self.clocks.sample(owner)));
        let mut advanced_clock = false;
        let mut history = owner.zip(chain.chain).and_then(|(owner, stages)| {
            self.history
                .prepare(owner, chain.revision, ctx.size, stages, self.formats)
        });
        let mut retained = BTreeMap::<usize, (usize, Attachment)>::new();
        let mut target_capacity = RETAINED_TARGETS;
        let pipeline_capacity = chain.chain.map_or(MAX_PIPELINES, |chain| {
            MAX_PIPELINES.max(chain.passes().len())
        });
        let mut offline = chain
            .compiled
            .filter(|p| {
                crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native
                    && p.metal == (ctx.device.adapter_info().backend == wgpu::Backend::Metal)
                    && self.formats.sampled(OutputFormat::Rgba16Float) == HDR_FORMAT
                    && [original.texture().width(), original.texture().height()] == ctx.size
                    && final_target.is_none()
            })
            .into_iter()
            .flat_map(|p| p.runs.iter())
            .peekable();
        #[cfg(all(xrg_experiment, xrg_live))]
        let planned = self.plan_effects(
            ctx,
            queue,
            chain,
            original,
            (leases, final_target),
            pipeline_capacity,
            &mut stats,
        );
        #[cfg(all(xrg_experiment, xrg_live))]
        {
            stats.route = match planned.as_ref() {
                Some(p) if !p.programs.is_empty() => "xrs-fused",
                Some(_) => self.graph.route(),
                None if chain.needs_depth() || chain.needs_surface() => "depth or surface boundary",
                None if chain.chain.is_some_and(|c| c.passes().len() < 2) => "single pass",
                None => self.graph.fallback(chain.feature),
            };
        }
        let declared = chain.passes().enumerate();
        if chain.compiled.is_some() {
            stats.route = "offline sequential fallback";
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        let declared = planned
            .iter()
            .zip(chain.chain)
            .flat_map(|(plan, effects)| {
                plan.schedule.order.iter().map(move |id| {
                    let index = id.index();
                    (index, EffectSettings::from_pass(&effects.passes()[index]))
                })
            })
            .chain(declared.take(if planned.is_some() { 0 } else { usize::MAX }));
        #[cfg(all(xrg_experiment, xrg_live))]
        let can_schedule = planned.is_none() && self.graph.allow_local();
        #[cfg(not(all(xrg_experiment, xrg_live)))]
        let can_schedule = true;
        let local = if can_schedule && final_target.is_none() {
            self.local_frame(ctx, chain, original, leases, pipeline_capacity, &mut stats)
        } else {
            None
        };
        let local_order = local.iter().zip(chain.chain).flat_map(|(frame, effects)| {
            frame
                .order()
                .iter()
                .map(move |&i| (i, EffectSettings::from_pass(&effects.passes()[i])))
        });
        let mut passes = local_order
            .chain(declared.take(if local.is_some() { 0 } else { usize::MAX }))
            .peekable();
        'stage: while let Some((index, settings)) = passes.next() {
            // The fallback chain only reads the preceding output. Advance
            // over a compiled range once its draw or dispatch was recorded.
            if let Some(run) = offline.next_if(|run| run.first == index)
                && let Some(stages) = chain.chain
                && run.matches(stages)
            {
                let previous = last.as_ref().map_or(original, |pass| &pass.view);
                let variants = run.variants();
                #[cfg(not(target_arch = "wasm32"))]
                let compiling = variants
                    .map(|v| v.is_some_and(|p| self.warming.iter().any(|j| j.contains(&p.wgsl))));
                #[cfg(target_arch = "wasm32")]
                let compiling = [false; 3];
                let choose = |trials: &mut tune::Trials| {
                    trials.choose(
                        ctx.device,
                        ctx.size,
                        run,
                        owner,
                        previous.texture().format(),
                        compiling,
                    )
                };
                #[cfg(test)]
                let (decision, mut control) = if self.trials.reference.is_some() {
                    self.trials.original(ctx.device, queue, ctx.size, run)
                } else {
                    (choose(&mut self.trials), None)
                };
                #[cfg(not(test))]
                let decision = choose(&mut self.trials);
                for (position, index_in_family) in decision.order.into_iter().enumerate() {
                    let Some(run) = variants[index_in_family] else {
                        continue;
                    };
                    #[cfg(not(target_arch = "wasm32"))]
                    if position == 0
                        && index_in_family != decision.incumbent
                        && self.prepare_challenger(ctx.device, run)
                    {
                        self.trials.defer(decision);
                        continue;
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if self.warming.iter().any(|task| task.contains(&run.wgsl)) {
                        if position == 0 {
                            self.trials.defer(decision);
                        }
                        continue;
                    }
                    let measurement = if position == 0 {
                        self.trials.begin(ctx.device, queue, decision)
                    } else {
                        None
                    };
                    #[cfg(test)]
                    let measurement =
                        measurement.or_else(|| if position == 0 { control.take() } else { None });
                    let inputs = PassInputs {
                        compiled: Some((run, &stages.passes()[index..index + run.count])),
                        #[cfg(all(xrg_experiment, xrg_live))]
                        joined: None,
                        original,
                        input: previous,
                        previous,
                        buffers: &[],
                        retained: &retained,
                        destination: None,
                        clock: EffectClock::default(),
                        camera: None,
                    };
                    if let Some(output) = self.render_pass(
                        ctx,
                        inputs,
                        (None, None),
                        settings,
                        pipeline_capacity,
                        &mut stats,
                        leases,
                        queue,
                    ) {
                        if let Some(probe) = measurement {
                            probe.finish(ctx.encoder);
                        }
                        stats.route = if run.count != stages.passes().len() {
                            "aot-segmented"
                        } else if run.group.is_some() {
                            "aot-compute"
                        } else {
                            "aot-fused"
                        };
                        last = Some(output);
                        passes.nth(run.count - 2);
                        continue 'stage;
                    }
                    drop(measurement);
                    self.trials.reject(decision, index_in_family);
                }
            }
            // The tail owns the destination, the head owns the incoming image.
            let input_index = index;
            #[cfg(all(xrg_experiment, xrg_live))]
            let joined = planned
                .as_ref()
                .and_then(|p| p.programs.get(&index))
                .zip(chain.chain);
            #[cfg(all(xrg_experiment, xrg_live))]
            let (input_index, settings) =
                joined.map_or((input_index, settings), |(program, chain)| {
                    let first = program.stages[0];
                    (first, EffectSettings::from_pass(&chain.passes()[first]))
                });
            let previous = last.as_ref().map_or(original, |pass| &pass.view);
            #[cfg(all(xrg_experiment, xrg_live))]
            let previous = planned
                .as_ref()
                .and_then(|p| p.image(input_index.checked_sub(1)?))
                .map_or(if input_index == 0 { original } else { previous }, |a| {
                    &a.view
                });
            let previous = local.as_ref().map_or(previous, |frame| {
                input_index
                    .checked_sub(1)
                    .and_then(|index| frame.image(index))
                    .map_or(original, |a| &a.view)
            });
            let route = chain.chain.and_then(|chain| chain.route(input_index));
            let lookup = |producer| retained.get(&producer).map(|(_, target)| &target.view);
            #[cfg(all(xrg_experiment, xrg_live))]
            let lookup = |producer| {
                planned
                    .as_ref()
                    .and_then(|p| p.image(producer))
                    .map(|a| &a.view)
                    .or_else(|| lookup(producer))
            };
            let lookup = |producer| {
                local
                    .as_ref()
                    .and_then(|frame| frame.image(producer))
                    .map(|a| &a.view)
                    .or_else(|| lookup(producer))
            };
            let input = match route.map(|route| route.input) {
                None | Some(Input::Previous) => previous,
                Some(Input::Original) => original,
                Some(Input::Named(producer)) => lookup(producer).unwrap_or(original),
            };
            #[cfg(all(xrg_experiment, xrg_live))]
            if let Some((program, chain)) = joined
                && let Some(dest) = planned.as_ref().and_then(|p| p.image(index))
                && program.dispatch(ctx, chain, input, dest, &mut self.inputs, queue)
            {
                stats.passes += 1;
                stats.pixels += dest.size.into_iter().map(u64::from).product::<u64>();
                last = Some(dest.clone());
                continue;
            }
            let mut buffers: [BufferTexture<'_>; MAX_BUFFERS] =
                std::array::from_fn(|_| BufferTexture {
                    view: None,
                    sampling: BufferSampling::DEFAULT,
                    encoding: BufferEncoding::default(),
                    nearest: false,
                    cube: false,
                    volume: false,
                    projection: None,
                });
            let count = route.map_or(0, |route| {
                for (slot, buffer) in buffers.iter_mut().zip(route.buffers.iter()) {
                    let mut encoding = BufferEncoding::default();
                    let mut nearest = false;
                    let mut projection = None;
                    let mut cube = false;
                    let mut volume = false;
                    let view = match buffer.source.as_ref() {
                        None => None,
                        Some(BufferSource::Current(producer)) => {
                            lookup(*producer).map(Cow::Borrowed)
                        }
                        Some(BufferSource::History(producer)) => history
                            .as_ref()
                            .and_then(|history| history.previous(*producer))
                            .map(Cow::Borrowed),
                        Some(BufferSource::Image(image)) => {
                            encoding = BufferEncoding::Straight;
                            Some(Cow::Owned(self.images.borrow_mut().sampled_input_view(
                                ctx.device,
                                queue,
                                &image.image,
                                image.color,
                                buffer.sampling,
                            )))
                        }
                        Some(BufferSource::Cubemap(texture)) => {
                            let view = self
                                .images
                                .borrow_mut()
                                .cubemap_view(ctx.device, queue, texture);
                            cube = view.is_some();
                            encoding = BufferEncoding::Straight;
                            view.map(Cow::Owned)
                        }
                        Some(BufferSource::Volume(texture)) => {
                            let view = self.images.borrow_mut().volume_view(
                                ctx.device,
                                queue,
                                texture,
                                buffer.sampling,
                            );
                            volume = view.is_some();
                            encoding = BufferEncoding::Straight;
                            view.map(Cow::Owned)
                        }
                        Some(BufferSource::Capture(read)) => captures
                            .and_then(|captures| capture_view(captures, read))
                            .map(|(capture, attachment)| {
                                if attachment != CaptureAttachment::Color {
                                    encoding = BufferEncoding::Straight;
                                }
                                nearest = attachment == CaptureAttachment::Depth
                                    || !capture
                                        .view
                                        .texture()
                                        .format()
                                        .guaranteed_format_features(ctx.device.features())
                                        .flags
                                        .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE);
                                projection = capture.projection.as_deref();
                                Cow::Borrowed(&capture.view)
                            }),
                        Some(BufferSource::Item(name)) => sampled_item(items, name).map(|item| {
                            if let Some((attachment, capture)) = &item.capture
                                && *attachment != CaptureAttachment::Color
                            {
                                encoding = BufferEncoding::Straight;
                                nearest = *attachment == CaptureAttachment::Depth
                                    || !capture
                                        .view
                                        .texture()
                                        .format()
                                        .guaranteed_format_features(ctx.device.features())
                                        .flags
                                        .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE);
                                projection = capture.projection.as_deref();
                                return Cow::Borrowed(&capture.view);
                            }
                            if !item.linear_premultiplied {
                                encoding = BufferEncoding::SrgbPremultiplied;
                            }
                            Cow::Borrowed(&item.view)
                        }),
                    };
                    *slot = BufferTexture {
                        view,
                        sampling: buffer.sampling,
                        encoding,
                        nearest,
                        cube,
                        volume,
                        projection,
                    };
                }
                route.buffers.len()
            });
            let destination = history.as_ref().and_then(|history| {
                let (attachment, allocated) = history.destination(ctx.device, index)?;
                stats.history_allocations += u64::from(allocated);
                if allocated {
                    stats.allocated_bytes +=
                        texture_bytes(attachment.size, attachment.view.texture().format());
                }
                Some(attachment)
            });
            let save_history = destination.is_some();
            let destination = destination.or_else(|| {
                let target = final_target.filter(|target| {
                    passes.peek().is_none()
                        && target.size == effect_size(ctx.size, settings.scale)
                        && target.view.texture().format() == self.formats.sampled(settings.format)
                })?;
                Some(Attachment {
                    size: target.size,
                    view: target.view.clone(),
                })
            });
            #[cfg(all(xrg_experiment, xrg_live))]
            let destination = destination.or_else(|| planned.as_ref()?.image(index).cloned());
            let destination = destination.or_else(|| local.as_ref()?.image(index).cloned());
            let inputs = PassInputs {
                compiled: None,
                #[cfg(all(xrg_experiment, xrg_live))]
                joined,
                original,
                input,
                previous,
                buffers: &buffers[..count],
                retained: &retained,
                destination,
                clock: clock.map_or(EffectClock::default(), |(_, sample)| sample.clock),
                camera: camera
                    .as_ref()
                    .filter(|_| needs_effect_camera(settings.source)),
            };
            target_capacity = target_capacity.max(retained.len() + 2);
            let rendered = self.render_pass(
                ctx,
                inputs,
                (depth, surface),
                settings,
                pipeline_capacity,
                &mut stats,
                leases,
                queue,
            );
            retained.retain(|_, (last_read, _)| *last_read > index);
            if let Some(rendered) = rendered {
                advanced_clock |= needs_effect_clock(settings.source);
                if save_history && let Some(history) = &mut history {
                    history.written(index, &rendered);
                }
                #[cfg(all(xrg_experiment, xrg_live))]
                let route = route.filter(|_| planned.is_none());
                if let Some(route) =
                    route.filter(|route| local.is_none() && route.last_read > index)
                {
                    retained.insert(
                        index,
                        (
                            route.last_read,
                            Attachment {
                                size: rendered.size,
                                view: rendered.view.clone(),
                            },
                        ),
                    );
                }
                last = Some(rendered);
            }
        }
        if let Some(history) = history {
            self.history.record(history);
        }
        if let Some((owner, sample)) = clock.filter(|_| advanced_clock) {
            self.clocks.record(owner, sample);
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        if let Some(mut plan) = planned {
            if let Some(probe) = plan.probe.take() {
                probe.finish(ctx.encoder);
            }
            // An externally supplied capture target is not a pool member.
            if let Some(output) = plan.image(plan.schedule.bindings.len() - 1) {
                last = Some(output.clone());
            }
            target_capacity = target_capacity
                .max(plan.textures.len())
                .max(self.graph.calibration_slots());
            for texture in plan.textures {
                self.outputs.push_front(texture);
            }
        }
        if let Some(frame) = local {
            last = chain
                .chain
                .and_then(|c| frame.image(c.passes().len() - 1))
                .cloned();
            target_capacity = target_capacity.max(frame.textures.len());
            for texture in frame.textures {
                self.outputs.push_front(texture);
            }
        }
        self.outputs.truncate(target_capacity);
        #[cfg(all(xrg_experiment, xrg_live))]
        self.trim_graph_pool();
        self.inputs.retain_views(original, &self.outputs);
        (last, stats)
    }

    fn render_pass(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        inputs: PassInputs<'_>,
        (depth, surface): (Option<&FocusDepth>, Option<&EffectSurface>),
        settings: EffectSettings<'_>,
        pipeline_capacity: usize,
        stats: &mut EffectStats,
        leases: &DisplayLeases,
        queue: &wgpu::Queue,
    ) -> Option<Attachment> {
        let surface = surface.filter(|_| settings.surface);
        let depth = surface
            .map(|surface| &surface.depth)
            .or(depth.filter(|_| settings.depth));
        let kind = match depth {
            Some(_) if surface.is_some() => DepthInput::Surface,
            Some(depth) if depth.multisampled => DepthInput::Multisampled,
            Some(_) => DepthInput::Single,
            None => DepthInput::None,
        };
        let reverse_depth = kind == DepthInput::Multisampled
            && depth.is_some_and(|depth| depth.camera.reverse_depth());
        let count = inputs.buffers.len();
        let nearest_buffers = inputs
            .buffers
            .iter()
            .enumerate()
            .fold(0u8, |bits, (index, input)| {
                bits | (u8::from(input.nearest) << index)
            });
        let format = self.formats.sampled(settings.format);
        let mut kinds = ShaderTextureKinds::PLANAR;
        for (index, input) in inputs.buffers.iter().enumerate() {
            kinds.cubemaps |= u8::from(input.cube) << index;
            kinds.volumes |= u8::from(input.volume) << index;
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        let fused = inputs.joined.and_then(|(joined, _)| joined.fragment());
        #[cfg(not(all(xrg_experiment, xrg_live)))]
        let fused: Option<&Program> = None;
        let kernel = if let Some((run, _)) = inputs.compiled
            && let Some(group) = run.group
        {
            Some((
                offline_kernel(&mut self.kernels, ctx, run, group, pipeline_capacity, stats)?,
                group,
            ))
        } else {
            None
        };
        let program = if kernel.is_some() {
            None
        } else {
            Some(match fused {
                Some(program) => program,
                None => effect_program(
                    &mut self.pipelines,
                    ctx.device,
                    inputs
                        .compiled
                        .map_or(ShaderInput::Authored(settings.source), |(run, _)| {
                            ShaderInput::Compiled(&run.wgsl)
                        }),
                    (kind, reverse_depth),
                    (count, nearest_buffers, kinds),
                    format,
                    pipeline_capacity,
                    stats,
                )?,
            })
        };
        for sampling in std::iter::once(BufferSampling::DEFAULT)
            .chain(inputs.buffers.iter().map(|buffer| buffer.sampling))
        {
            self.samplers.entry(sampling).or_insert_with(|| {
                ctx.device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("XRack scene effect sampler"),
                    address_mode_u: address(sampling.wrap[0]),
                    address_mode_v: address(sampling.wrap[1]),
                    address_mode_w: address(sampling.wrap_w),
                    mag_filter: filter(sampling.mag_filter),
                    min_filter: filter(sampling.min_filter),
                    mipmap_filter: if sampling.mip_filter == Some(TextureFilter::Linear) {
                        wgpu::MipmapFilterMode::Linear
                    } else {
                        wgpu::MipmapFilterMode::Nearest
                    },
                    ..Default::default()
                })
            });
        }
        let sampler = self.samplers.get(&BufferSampling::DEFAULT)?;
        let size = effect_size(ctx.size, settings.scale);
        let history = inputs.destination.is_some();
        let mut usage =
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        // Calibration may switch kernels each frame. A single compatible
        // render/storage attachment avoids keeping two full-resolution pairs.
        if kernel.is_some()
            || (self.trials.enabled
                && inputs
                    .compiled
                    .is_some_and(|(run, _)| run.alternate.is_some() || run.compact.is_some())
                && format
                    .guaranteed_format_features(ctx.device.features())
                    .allowed_usages
                    .contains(wgpu::TextureUsages::STORAGE_BINDING))
        {
            usage |= wgpu::TextureUsages::STORAGE_BINDING;
        }
        let output = inputs.destination.unwrap_or_else(|| {
            let previous = self.outputs.iter().position(|slot| {
                slot.size == size
                    && slot.view.texture().format() == format
                    && slot.view.texture().usage().contains(usage)
                    && !leases.contains(&slot.view)
                    && slot.view.texture() != ctx.target.texture()
                    && slot.view.texture() != inputs.previous.texture()
                    && slot.view.texture() != inputs.original.texture()
                    && slot.view.texture() != inputs.input.texture()
                    && !inputs
                        .retained
                        .values()
                        .any(|(_, active)| active.view.texture() == slot.view.texture())
            });
            let cached = previous.and_then(|index| self.outputs.remove(index));
            cached.unwrap_or_else(|| Attachment {
                size,
                view: {
                    stats.allocations += 1;
                    stats.allocated_bytes += texture_bytes(size, format);
                    attachment_view(
                        ctx.device,
                        size,
                        format,
                        1,
                        usage,
                        "XRack scene effect output",
                    )
                },
            })
        });
        let mut bytes = Vec::with_capacity(48);
        append_floats(
            &mut bytes,
            [size[0] as f32, size[1] as f32, settings.strength],
        );
        let mask = inputs
            .buffers
            .iter()
            .enumerate()
            .fold(0u32, |mask, (index, view)| {
                mask | (u32::from(view.view.is_some()) << index)
            });
        bytes.extend_from_slice(&mask.to_ne_bytes());
        let [x, y, z] = settings.parameters;
        append_floats(&mut bytes, [x, y, z, inputs.clock.elapsed.as_secs_f32()]);
        let encoding = inputs
            .buffers
            .iter()
            .enumerate()
            .fold(0u32, |encoding, (index, buffer)| {
                encoding | ((buffer.encoding as u32) << (2 * index))
            });
        bytes.extend_from_slice(&encoding.to_ne_bytes());
        let anisotropy = inputs
            .buffers
            .iter()
            .enumerate()
            .fold(0u32, |bits, (index, buffer)| {
                bits | (buffer.sampling.anisotropy_bits() << (4 * index))
            });
        bytes.extend_from_slice(&anisotropy.to_ne_bytes());
        bytes.extend_from_slice(&inputs.clock.frame.to_ne_bytes());
        append_floats(&mut bytes, [inputs.clock.delta.as_secs_f32()]);
        #[cfg(all(xrg_experiment, xrg_live))]
        if let Some((joined, chain)) = inputs.joined {
            joined.append_uniforms(&mut bytes, chain);
        }
        if let Some((_, stages)) = inputs.compiled {
            for stage in stages {
                let [x, y, z] = stage.parameters;
                append_floats(&mut bytes, [x, y, z, stage.strength]);
            }
        }
        let uniform = self.inputs.upload(ctx.device, queue, &bytes);
        if let Some((pipeline, group)) = kernel {
            dispatch_neighborhood(
                ctx,
                pipeline,
                group,
                inputs.input,
                &output,
                &uniform,
                &mut self.inputs,
            );
            stats.passes += 1;
            stats.pixels += size.into_iter().map(u64::from).product::<u64>();
            self.outputs.push_front(output.clone());
            return Some(output);
        }
        let program = program?;
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(inputs.input),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: uniform.resource(true),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(inputs.original),
            },
        ];
        if let Some(depth) = depth {
            entries.push(wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&depth.view),
            });
        }
        if let Some(surface) = surface {
            entries.extend([
                wgpu::BindGroupEntry {
                    binding: SURFACE_BINDING,
                    resource: wgpu::BindingResource::TextureView(&surface.view),
                },
                wgpu::BindGroupEntry {
                    binding: SURFACE_CAMERA_BINDING,
                    resource: surface.inverse.as_entire_binding(),
                },
            ]);
        }
        if let Some(camera) = inputs.camera {
            entries.push(wgpu::BindGroupEntry {
                binding: EFFECT_CAMERA_BINDING,
                resource: camera.as_entire_binding(),
            });
        }
        let named_uniforms = if program.uniforms.is_empty() {
            None
        } else {
            let words = pack_uniforms(
                &program.uniforms, settings.uniforms, effect_linear_rgba, true,
            )
            .map_err(|error| tracing::warn!(%error, "XRack disabled a scene effect with invalid uniforms"))
            .ok()?;
            let bytes: Vec<_> = words
                .into_iter()
                .flatten()
                .flat_map(u32::to_ne_bytes)
                .collect();
            Some(buffer(
                ctx.device,
                "XRack scene effect named uniforms",
                &bytes,
                wgpu::BufferUsages::UNIFORM,
            ))
        };
        if let Some(named_uniforms) = &named_uniforms {
            entries.push(wgpu::BindGroupEntry {
                binding: EFFECT_UNIFORMS_BINDING,
                resource: named_uniforms.as_entire_binding(),
            });
        }
        let projections =
            (nearest_buffers != 0 && needs_capture_position(settings.source)).then(|| {
                self.projections.borrow_mut().get(
                    ctx.device,
                    count,
                    inputs.buffers.iter().map(|buffer| buffer.projection),
                )
            });
        if let Some(projections) = &projections {
            entries.push(wgpu::BindGroupEntry {
                binding: CAPTURE_CAMERA_BINDING,
                resource: projections.as_entire_binding(),
            });
        }
        entries.extend(
            inputs
                .buffers
                .iter()
                .enumerate()
                .flat_map(|(index, buffer)| {
                    let (texture, sampler_binding) = buffer_bindings(index);
                    let configured = self.samplers.get(&buffer.sampling).unwrap_or(sampler);
                    [
                        wgpu::BindGroupEntry {
                            binding: texture,
                            resource: wgpu::BindingResource::TextureView(
                                buffer.view.as_deref().unwrap_or(inputs.original),
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: sampler_binding,
                            resource: wgpu::BindingResource::Sampler(configured),
                        },
                    ]
                }),
        );
        let create = || {
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("XRack scene effect inputs"),
                layout: &program.layout,
                entries: &entries,
            })
        };
        let bindings = if entries.len() == 4 {
            self.inputs.bind(
                inputs::ProgramKey::Draw(program.layout.clone(), sampler.clone()),
                &uniform,
                inputs.input,
                inputs.original,
                create,
            )
        } else {
            create()
        };
        if crate::rdg::capturing() {
            let reads = entries.iter().filter_map(|entry| match &entry.resource {
                wgpu::BindingResource::TextureView(view) => Some(*view),
                _ => None,
            });
            crate::rdg::record_images(
                if inputs.compiled.is_some() {
                    "offline fragment"
                } else {
                    "scene effect"
                },
                crate::rdg::Pipe::Graphics,
                reads,
                &output.view,
            );
        }
        let mut pass = crate::viewport_gpu_timing::render_pass(
            ctx.encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack scene effect"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &output.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        pass.set_pipeline(&program.pipeline);
        pass.set_bind_group(0, &bindings, &[uniform.offset]);
        pass.draw(0..program.vertex_count, 0..1);
        drop(pass);
        stats.passes += 1;
        stats.pixels += size.into_iter().map(u64::from).product::<u64>();
        if history {
            Some(output)
        } else {
            let result = output.clone();
            self.outputs.push_front(output);
            Some(result)
        }
    }
}

fn dispatch_neighborhood(
    ctx: &mut GpuPaintContext<'_>,
    pipeline: &wgpu::ComputePipeline,
    group: [u32; 2],
    source: &wgpu::TextureView,
    dest: &Attachment,
    uniform: &inputs::Record,
    cache: &mut inputs::Inputs,
) {
    let [w, h] = dest.size;
    let bindings = cache.bind(
        inputs::ProgramKey::Compute(pipeline.clone(), uniform.offset),
        uniform,
        source,
        &dest.view,
        || {
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("XRS neighborhood inputs"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: uniform.resource(false),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&dest.view),
                    },
                ],
            })
        },
    );
    if crate::rdg::capturing() {
        crate::rdg::record_images(
            "XRS neighborhood",
            crate::rdg::Pipe::Compute,
            std::iter::once(source),
            &dest.view,
        );
    }
    let mut pass = crate::viewport_gpu_timing::compute_pass(
        ctx.encoder,
        &wgpu::ComputePassDescriptor {
            label: Some("XRS neighborhood"),
            timestamp_writes: None,
        },
    );
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bindings, &[]);
    pass.dispatch_workgroups(w.div_ceil(group[0]), h.div_ceil(group[1]), 1);
}

// RGBA16Float raster stores on NVIDIA Vulkan and llvmpipe truncate.
// Legacy packages have no precision override and retain their original path.
const TRUNCATE_STORE: &str = "XRS_TRUNCATE_STORE";
fn truncate_effect_stores(device: &wgpu::Device, source: &wgpu::ShaderSource<'_>) -> bool {
    let info = device.adapter_info();
    if info.backend != wgpu::Backend::Vulkan || (info.vendor != 0x10de && info.driver != "llvmpipe")
    {
        return false;
    }
    match source {
        wgpu::ShaderSource::Wgsl(text) => text.contains("override XRS_TRUNCATE_STORE:"),
        #[cfg(all(xrg_experiment, xrg_live))]
        wgpu::ShaderSource::Naga(module) => module
            .overrides
            .iter()
            .any(|(_, setting)| setting.name.as_deref() == Some(TRUNCATE_STORE)),
        _ => false,
    }
}

fn neighborhood_pipeline(
    device: &wgpu::Device,
    source: wgpu::ShaderSource<'_>,
) -> Result<wgpu::ComputePipeline, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let truncate = truncate_effect_stores(device, &source);
    let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRS neighborhood"),
        source,
    });
    let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("XRS neighborhood"),
        layout: None,
        module: &shader,
        entry_point: Some("xrs_neighborhood"),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: if truncate {
                &[(TRUNCATE_STORE, 1.)]
            } else {
                &[]
            },
            ..Default::default()
        },
        cache: None,
    });
    if let Some(error) = pollster::block_on(scope.pop()) {
        return Err(error.to_string());
    }
    Ok(pipeline)
}

fn prefer_compute(device: &wgpu::Device, size: [u32; 2], tile: &CompiledRun) -> bool {
    let Some([x, y]) = tile.group else {
        return false;
    };
    let limits = device.limits();
    if tile.shared > limits.max_compute_workgroup_storage_size
        || tile.replay <= 4
        || size[0] < x
        || size[1] < y
    {
        return false;
    }
    #[cfg(xrg_experiment)]
    {
        use xrg_plans::graph::cost::{Route, Work};
        let hardware = super::xrg_view::profile(device);
        let mut work = Work {
            replay: tile.replay,
            ..Default::default()
        };
        work.add(hardware, size, [x, y], tile.shared);
        hardware.initial(work) == Route::Compute
    }
    #[cfg(not(xrg_experiment))]
    {
        let mib = match device.adapter_info().device_type {
            wgpu::DeviceType::Cpu => return false,
            wgpu::DeviceType::DiscreteGpu => 192,
            wgpu::DeviceType::IntegratedGpu => 96,
            _ => 48,
        };
        let groups = u64::from(size[0].div_ceil(x)) * u64::from(size[1].div_ceil(y));
        groups.saturating_mul(u64::from(tile.shared)) <= mib * 1024 * 1024
    }
}

struct OfflineKernel {
    source: std::sync::Arc<str>,
    pipeline: Option<wgpu::ComputePipeline>,
}

fn offline_kernel<'a>(
    cache: &'a mut VecDeque<OfflineKernel>,
    ctx: &GpuPaintContext<'_>,
    run: &CompiledRun,
    [x, y]: [u32; 2],
    capacity: usize,
    stats: &mut EffectStats,
) -> Option<&'a wgpu::ComputePipeline> {
    let limits = ctx.device.limits();
    if x > limits.max_compute_workgroup_size_x
        || y > limits.max_compute_workgroup_size_y
        || x.checked_mul(y)? > limits.max_compute_invocations_per_workgroup
        || ctx.size[0].div_ceil(x) > limits.max_compute_workgroups_per_dimension
        || ctx.size[1].div_ceil(y) > limits.max_compute_workgroups_per_dimension
        || !HDR_FORMAT
            .guaranteed_format_features(ctx.device.features())
            .allowed_usages
            .contains(wgpu::TextureUsages::STORAGE_BINDING)
    {
        return None;
    }
    let cached = cache
        .iter()
        .position(|p| p.source == run.wgsl)
        .and_then(|i| cache.remove(i));
    let entry = cached.unwrap_or_else(|| {
        stats.pipelines += 1;
        OfflineKernel {
            source: run.wgsl.clone(),
            pipeline: neighborhood_pipeline(
                ctx.device,
                wgpu::ShaderSource::Wgsl(Cow::Borrowed(&run.wgsl)),
            )
            .map_err(|error| tracing::warn!(%error, "XRack disabled an offline compute shader"))
            .ok(),
        }
    });
    cache.truncate(capacity - 1);
    cache.push_front(entry);
    cache.front()?.pipeline.as_ref()
}

enum ShaderInput<'a> {
    Authored(&'a str),
    Compiled(&'a str),
}

// Preflight uses the same device validation and LRU as normal execution.
fn effect_program<'p>(
    pipelines: &'p mut VecDeque<Pipeline>,
    device: &wgpu::Device,
    input: ShaderInput<'_>,
    (kind, reverse_depth): (DepthInput, bool),
    (count, nearest_buffers, kinds): (usize, u8, ShaderTextureKinds),
    format: wgpu::TextureFormat,
    pipeline_capacity: usize,
    stats: &mut EffectStats,
) -> Option<&'p Program> {
    let (source, compiled) = match input {
        ShaderInput::Authored(s) => (s, false),
        ShaderInput::Compiled(s) => (s, true),
    };
    let cached = pipelines
        .iter()
        .position(|entry| {
            entry.source.as_ref() == source
                && entry.compiled == compiled
                && entry.depth == kind
                && entry.reverse_depth == reverse_depth
                && entry.buffers == count
                && entry.nearest_buffers == nearest_buffers
                && entry.kinds == kinds
                && entry.format == format
        })
        .and_then(|index| pipelines.remove(index));
    stats.pipelines += u64::from(cached.is_none());
    let entry = cached.unwrap_or_else(|| Pipeline {
        source: source.into(),
        compiled,
        depth: kind,
        reverse_depth,
        buffers: count,
        nearest_buffers,
        kinds,
        format,
        program: if compiled {
            Program::from_shader(
                device,
                "",
                (DepthInput::None, false),
                0,
                (0, ShaderTextureKinds::PLANAR),
                format,
                wgpu::ShaderSource::Wgsl(Cow::Borrowed(source)),
            )
        } else {
            Program::new(
                device,
                source,
                (kind, reverse_depth),
                count,
                (nearest_buffers, kinds),
                format,
            )
        }
        .map_err(|error| tracing::warn!(%error, "XRack disabled an invalid scene effect"))
        .ok(),
    });
    pipelines.truncate(pipeline_capacity - 1);
    pipelines.push_front(entry);
    pipelines.front().and_then(|entry| entry.program.as_ref())
}

fn effect_camera_buffer(device: &wgpu::Device, camera: Option<SceneCamera>) -> wgpu::Buffer {
    let matrices = camera.and_then(|camera| camera.effect_matrix_rows());
    let identity = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut bytes = Vec::with_capacity(208);
    for rows in matrices.unwrap_or([identity; 3]) {
        for column in 0..4 {
            append_floats(&mut bytes, rows.map(|row| row[column]));
        }
    }
    append_floats(
        &mut bytes,
        [u8::from(matrices.is_some()) as f32, 0.0, 0.0, 0.0],
    );
    buffer(
        device,
        "XRack scene effect camera",
        &bytes,
        wgpu::BufferUsages::UNIFORM,
    )
}

fn effect_linear_rgba(color: Color) -> [f32; 4] {
    let [r, g, b] = linear_color(color);
    [r, g, b, f32::from(color.0 as u8) / 255.0]
}

impl Program {
    fn new(
        device: &wgpu::Device,
        source: &str,
        (depth, reverse_depth): (DepthInput, bool),
        buffers: usize,
        (nearest_buffers, kinds): (u8, ShaderTextureKinds),
        format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        let wgsl = shader(source, depth, buffers, nearest_buffers, kinds);
        Self::from_shader(
            device,
            source,
            (depth, reverse_depth),
            buffers,
            (nearest_buffers, kinds),
            format,
            wgpu::ShaderSource::Wgsl(Cow::Owned(wgsl)),
        )
    }

    fn from_shader(
        device: &wgpu::Device,
        source: &str,
        (depth, reverse_depth): (DepthInput, bool),
        buffers: usize,
        (nearest_buffers, kinds): (u8, ShaderTextureKinds),
        format: wgpu::TextureFormat,
        shader_source: wgpu::ShaderSource<'_>,
    ) -> Result<Self, String> {
        let uniforms = effect_uniform_fields(source);
        let custom_vertex = has_effect_vertex(source);
        let visibility = if custom_vertex {
            wgpu::ShaderStages::VERTEX_FRAGMENT
        } else {
            wgpu::ShaderStages::FRAGMENT
        };
        let binding = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let texture = |sample_type, multisampled| wgpu::BindingType::Texture {
            sample_type,
            multisampled,
            view_dimension: wgpu::TextureViewDimension::D2,
        };
        let mut entries = vec![
            binding(
                0,
                texture(wgpu::TextureSampleType::Float { filterable: true }, false),
            ),
            binding(
                1,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
            binding(
                2,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
            ),
            binding(
                4,
                texture(wgpu::TextureSampleType::Float { filterable: true }, false),
            ),
        ];
        if depth != DepthInput::None {
            entries.push(binding(
                3,
                texture(
                    wgpu::TextureSampleType::Depth,
                    depth == DepthInput::Multisampled,
                ),
            ));
        }
        if depth == DepthInput::Surface {
            entries.extend([
                binding(
                    SURFACE_BINDING,
                    texture(wgpu::TextureSampleType::Float { filterable: false }, false),
                ),
                binding(
                    SURFACE_CAMERA_BINDING,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ]);
        }
        if nearest_buffers != 0 && needs_capture_position(source) {
            entries.push(binding(
                CAPTURE_CAMERA_BINDING,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ));
        }
        if needs_effect_camera(source) {
            entries.push(binding(
                EFFECT_CAMERA_BINDING,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ));
        }
        if !uniforms.is_empty() {
            entries.push(binding(
                EFFECT_UNIFORMS_BINDING,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ));
        }
        entries.extend((0..buffers).flat_map(|index| {
            let (view, sampler) = buffer_bindings(index);
            [
                binding(
                    view,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float {
                            filterable: nearest_buffers & (1 << index) == 0,
                        },
                        multisampled: false,
                        view_dimension: shader_view_dimension(kinds, index),
                    },
                ),
                binding(
                    sampler,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ]
        }));
        let label = Some("XRack scene effect");
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label,
            entries: &entries,
        });
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let truncate = source.is_empty() && truncate_effect_stores(device, &shader_source);
        let constants = [
            ("XR_EFFECT_DATA", f64::from(format.components() < 4)),
            ("XR_EFFECT_REVERSE_DEPTH", f64::from(reverse_depth)),
            (TRUNCATE_STORE, 1.),
        ];
        let wgsl = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label,
            source: shader_source,
        });
        let vertex_constants = [("XR_EFFECT_REVERSE_DEPTH", f64::from(reverse_depth))];
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label,
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &wgsl,
                entry_point: Some("xr_effect_vertex"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: if custom_vertex {
                        &vertex_constants
                    } else {
                        &[]
                    },
                    ..Default::default()
                },
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &wgsl,
                entry_point: Some("xr_effect_fragment"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants[..2 + usize::from(truncate)],
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: if custom_vertex {
                    wgpu::PrimitiveTopology::TriangleStrip
                } else {
                    wgpu::PrimitiveTopology::TriangleList
                },
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.to_string());
        }
        Ok(Self {
            layout,
            pipeline,
            vertex_count: if custom_vertex { 4 } else { 3 },
            uniforms,
        })
    }
}
