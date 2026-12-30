//! Optional scene queries. Off does not allocate attachments or enable wgpu extensions.
#[cfg(test)]
mod coat_test;
mod dispatch;
mod light_history;
use light_history::LightHistory;
#[cfg(target_vendor = "apple")]
mod metal;
pub(crate) mod native;
mod path;
mod scene;
mod skin;
mod views;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod vulkan;
mod wave;
use super::{HDR_FORMAT, SceneCamera, SceneDrawStats, SceneObject};
use scene::{Scene, floats};
use std::sync::OnceLock;
pub(super) use views::{MaterialInputs, View};
use wgpu::{self as w, util::DeviceExt};
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::scene3d::{SceneLight, SceneLightSource};

#[derive(Clone, Copy, PartialEq)]
enum Backend {
    Default,
    Off,
    Auto,
    Compute,
    Query,
}
static MODE: OnceLock<Backend> = OnceLock::new();
static DEBUG: OnceLock<u32> = OnceLock::new();
/// Select an optional backend and diagnostic channel before the first renderer.
pub fn configure_ray_tracing(mode: &str, debug: &str) -> Result<(), String> {
    let selected = match mode {
        "auto" => Backend::Auto,
        "query" => Backend::Query,
        "compute" => Backend::Compute,
        "off" => Backend::Off,
        _ => return Err("Expected off, auto, query or compute".into()),
    };
    let channel = debug_channel(debug).ok_or("Unknown ray diagnostic channel")?;
    MODE.set(selected)
        .map_err(|_| "Ray tracing already initialized")?;
    DEBUG
        .set(channel)
        .map_err(|_| "Ray diagnostic channel already initialized".into())
}
fn debug_channel(debug: &str) -> Option<u32> {
    Some(match debug {
        "off" => 0,
        "shadow" => 1,
        "ao" => 2,
        "reflection" => 3,
        "gi" => 4,
        "instances" => 5,
        "lights" => 6,
        _ => return None,
    })
}
fn backend() -> Backend {
    *MODE.get_or_init(|| match std::env::var("XRACK_RAY_TRACING").as_deref() {
        Ok("auto" | "1") => Backend::Auto,
        Ok("query") => Backend::Query,
        Ok("compute") => Backend::Compute,
        Ok("off" | "0") => Backend::Off,
        Err(_) if std::env::var("XRACK_RT_MODE").as_deref() == Ok("path") => Backend::Auto,
        Err(_) => Backend::Default,
        _ => Backend::Off,
    })
}
// An authored viewport can opt into the portable BVH without requesting
// device extensions. Native queries still require startup-time negotiation.
pub(super) fn enabled(node: &xrack_runtime::Node, device: &w::Device) -> bool {
    view_enabled(
        node,
        backend(),
        device
            .features()
            .contains(w::Features::EXPERIMENTAL_RAY_QUERY),
        settings().scene_only,
    )
}

fn view_enabled(node: &xrack_runtime::Node, mode: Backend, native: bool, scene_only: bool) -> bool {
    let inherited = !scene_only && (mode != Backend::Default || native);
    mode != Backend::Off && node.boolean("ray-tracing", inherited)
}

/// Only skip implicit hybrid lighting. A requested tracing mode may need
/// primary visibility, emission or diagnostic signals on unlit geometry.
pub(super) fn automatic_lighting(node: &xrack_runtime::Node) -> bool {
    backend() == Backend::Default
        && !node.boolean("ray-tracing", false)
        && settings().debug == 0
        && settings().flags & PATH == 0
}

// World batches supply color and depth without motion for every receiver.
// Feedback can invalidate an otherwise static retained view. That redraw
// must not move the sample pattern or blend a stale world into the scene.
fn retained_world_sample(node: &xrack_runtime::Node, has_world: bool, flags: u32) -> bool {
    has_world
        && flags & PATH == 0
        && node.boolean("cache-rendering", false)
        && !node.boolean("ray-tracing", false)
        && !node.boolean("temporal-aa", false)
        && !matches!(node.int("progressive-aa"), Some(2 | 4 | 8))
}
fn auto_query(info: &w::AdapterInfo) -> bool {
    info.vendor == 0x10de
        && info.device_type == w::DeviceType::DiscreteGpu
        && matches!(info.backend, w::Backend::Vulkan | w::Backend::Dx12)
}

pub(super) fn motion_requested() -> bool {
    let s = settings();
    s.flags & PATH != 0 && s.denoise && s.temporal
}

pub(crate) async fn device(
    adapter: &w::Adapter,
    standard: w::DeviceDescriptor<'_>,
    compute: bool,
) -> Result<crate::rdg::DeviceQueues, String> {
    let mode = backend();
    if matches!(mode, Backend::Auto | Backend::Query)
        || (mode == Backend::Default && auto_query(&adapter.get_info()))
    {
        let mut desc = standard.clone();
        if native::request(&mut desc, adapter) {
            let cfg = settings();
            if cfg.indirect
                && cfg.flags & (GI | PATH) == GI
                && adapter.get_info().device_type == w::DeviceType::DiscreteGpu
            {
                request_gi_limits(&mut desc.required_limits, &adapter.limits());
            }
            match super::upscaler::request_device(adapter, &desc, compute).await {
                Ok(pair) => {
                    #[cfg(not(target_family = "wasm"))]
                    if let Err(e) = native::verify(&pair.0, &pair.1) {
                        if mode == Backend::Query {
                            return Err(format!("Native Ray Query probe failed: {e}"));
                        }
                        eprintln!("XRack native Ray Query probe failed: {e}, falling back");
                    } else {
                        if settings().log {
                            eprintln!(
                                "XRack RT verified {:?} hit and miss on {}",
                                adapter.get_info().backend,
                                adapter.get_info().name
                            );
                        }
                        return Ok(pair);
                    }
                    #[cfg(target_family = "wasm")]
                    return Ok(pair);
                }
                Err(err) if backend() == Backend::Query => return Err(err.to_string()),
                Err(err) => eprintln!("XRack Ray Query unavailable ({err}), using compute BVH"),
            }
        } else if backend() == Backend::Query {
            return Err("Ray Query is not supported by the selected adapter".into());
        }
    }
    super::upscaler::request_device(adapter, &standard, compute)
        .await
        .map_err(|e| format!("GPU device creation failed: {e}"))
}
const SHADOW: u32 = 1;
const AO: u32 = 2;
const REFLECTION: u32 = 4;
const GI: u32 = 8;
const PATH: u32 = 32;

// Each IndirectSample in gi.wgsl is 32 bytes. Two independent bindings
// ping-pong between frames, so a UHD history needs 253.125 MiB per binding.
const GI_SAMPLE_BYTES: u64 = 32;
const GI_UHD_BYTES: u64 = 3840 * 2160 * GI_SAMPLE_BYTES;
const GI_PORTABLE_BYTES: u64 = 96 << 20;

fn request_gi_limits(request: &mut w::Limits, available: &w::Limits) {
    let bytes = GI_UHD_BYTES
        .min(available.max_storage_buffer_binding_size)
        .min(available.max_buffer_size);
    request.max_buffer_size = request.max_buffer_size.max(bytes);
    request.max_storage_buffer_binding_size = request.max_storage_buffer_binding_size.max(bytes);
}

fn gi_history_bytes(extent: [u32; 2], limits: &w::Limits, discrete_query: bool) -> Option<u64> {
    let budget = if discrete_query {
        GI_UHD_BYTES
    } else {
        GI_PORTABLE_BYTES
    };
    let bytes = u64::from(extent[0])
        .checked_mul(u64::from(extent[1]))?
        .checked_mul(GI_SAMPLE_BYTES)?;
    (bytes > 0
        && bytes <= budget
        && bytes <= limits.max_buffer_size
        && bytes <= limits.max_storage_buffer_binding_size)
        .then_some(bytes)
}

#[test]
fn gi_history_obeys_adapter_limits_and_fits_two_uhd_buffers() {
    let mut request = w::Limits::default();
    let mut available = request.clone();
    available.max_storage_buffer_binding_size = 1 << 30;
    available.max_buffer_size = 1 << 30;
    request_gi_limits(&mut request, &available);
    assert_eq!(
        gi_history_bytes([3840, 2160], &request, true),
        Some(265_420_800)
    );
    assert_eq!(gi_history_bytes([3840, 2160], &request, false), None);
    assert_eq!(
        gi_history_bytes([1920, 1080], &request, false),
        Some(66_355_200)
    );
    assert_eq!(gi_history_bytes([0, 2160], &request, true), None);
    assert_eq!(gi_history_bytes([u32::MAX; 2], &request, true), None);
    assert_eq!(gi_history_bytes([4096, 2160], &available, true), None);
    let mut smaller = w::Limits::default();
    available.max_storage_buffer_binding_size = 128 << 20;
    request_gi_limits(&mut smaller, &available);
    assert_eq!(smaller.max_storage_buffer_binding_size, 128 << 20);
    assert_eq!(gi_history_bytes([3840, 2160], &smaller, true), None);
    assert_eq!(
        gi_history_bytes([1920, 1080], &smaller, true),
        Some(66_355_200)
    );
}

#[derive(Clone, PartialEq)]
pub(super) struct Probe {
    pub view: w::TextureView,
    pub sampler: w::Sampler,
    pub orientation: [[f32; 3]; 3],
    pub intensity: f32,
}

/// The ray pass sees an already shaded image. Each correction has one
/// owner, determined from the passes and atlas slots actually allocated.
#[derive(Default, PartialEq)]
pub(super) struct RasterLighting {
    pub lights: Vec<SceneLight>,
    pub ambient: [f32; 3],
    pub fog: [[f32; 4]; 3],
    pub background: [f32; 3],
    pub probe: Option<Probe>,
    pub mapped: Vec<bool>,
    pub occlusion: bool,
}

/// Reuse the raster light list without making buffer identity part of history.
pub(super) struct FrameLights {
    pub state: RasterLighting,
    pub buffer: w::Buffer,
}

impl RasterLighting {
    fn remaining(&self, requested: u32, screen: super::ScreenSettings, layers: u64) -> u32 {
        if requested & PATH != 0 {
            return PATH;
        }
        let sun = self.lights.iter().position(|l| {
            l.layers & layers != 0
                && l.casts_shadow
                && matches!(l.source, SceneLightSource::Directional { .. })
        });
        let mut flags = requested;
        if sun.is_none_or(|slot| self.mapped[slot]) {
            flags &= !SHADOW;
        }
        if self.occlusion || screen.indirect.is_some_and(|s| s.occlusion > 0.) {
            flags &= !AO;
        }
        if screen.indirect.is_some_and(|s| s.strength > 0.) {
            flags &= !GI;
        }
        if screen.reflection.is_some() {
            flags &= !REFLECTION;
        }
        flags
    }
}

pub(super) struct GuideOutput {
    pub hits: w::TextureView,
    pub reset: bool,
    pub light_motion: f32,
}

pub(super) struct Inputs<'a> {
    pub material_inputs: MaterialInputs,
    pub node: &'a xrack_runtime::Node,
    pub owner: Option<super::effect_history::Owner<'a>>,
    pub capture: Option<&'a super::EffectSurface>,
    pub rr: bool,
    pub queue: &'a w::Queue,
    pub color: &'a w::TextureView,
    pub depth: &'a w::TextureView,
    pub camera: SceneCamera,
    pub clip_offset: [f32; 2],
    pub objects: &'a [SceneObject],
    pub lighting: &'a FrameLights,
    pub screen: super::ScreenSettings,
    pub path: &'a [usize],
    pub motion: Option<&'a w::TextureView>,
}
// Store only encountered combinations. Adding a layer no longer doubles
// a per-view array, and a backend fallback cannot reuse a query pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ProgramKey {
    shading: path::Shading,
    fibers: bool,
    tissue: bool,
    multi: bool,
    query: bool,
    linear_lights: bool,
    compact: bool,
}

#[derive(Default)]
struct ProgramCache {
    // Shader programs are immutable. Acceleration structures and
    // temporal inputs are view-owned and must not live here.
    dispatch: [OnceLock<dispatch::Mode>; 2],
    shared_layers: OnceLock<bool>,
    pipelines: std::collections::HashMap<ProgramKey, Box<Programs>>,
}

#[derive(Default)]
struct Trace {
    material_inputs: MaterialInputs,
    recorded: bool,
    refining: bool,
    scene: Scene,
    history: Option<History>,
    motion: Option<std::rc::Rc<std::cell::RefCell<super::motion::MotionHistory>>>,
}
// Treat large edits and individual changes to very small scenes as cuts.
// Minor churn in a crowd still needs the pixel's depth, normal, radiance
// and velocity to agree before any sample can be reused.
fn population_cut(old: usize, new: usize) -> bool {
    old.abs_diff(new) > old.min(new) / 8
}

// The target counts complete, temporally filtered paths, including
// the initial frame. A weak handle distinguishes scene edits from jitter
// without keeping an entire viewport snapshot alive.
#[derive(Default)]
struct Refinement {
    source: Option<xrack_runtime::SharedNodeIdentity>,
    target: u16,
    drawn: u16,
}

impl Refinement {
    fn next(&mut self, node: &xrack_runtime::Node, changed: bool) -> bool {
        let target = node
            .int("path-accumulation-frames")
            .unwrap_or(1)
            .clamp(1, 256) as u16;
        if target == 1 {
            *self = Self::default();
            return false;
        }
        let same = self.source.as_ref().is_some_and(|old| old.matches(node));
        if self.target != target || (!same && changed) {
            self.target = target;
            self.drawn = 0;
        }
        if !same {
            self.source = Some(node.snapshot_identity());
        }
        self.drawn = self.drawn.saturating_add(1);
        self.drawn < target
    }
}

#[test]
fn idle_refinement_counts_frames_without_a_jitter_feedback_loop() {
    let mut node = xrack_runtime::Node::new("SceneView3D", None);
    let mut pass = Refinement::default();
    assert!(!pass.next(&node, true));
    node.set_property("path-accumulation-frames", 3_i64.into());
    assert!(pass.next(&node, true));
    assert!(pass.next(&node, false));
    assert!(!pass.next(&node, true));
    assert!(!pass.next(&node, true));
    node.set_property("camera-yaw", 34_f64.into());
    assert!(pass.next(&node, true));
    node.set_property("path-accumulation-frames", 0_i64.into());
    assert!(!pass.next(&node, true));
    node.set_property("path-accumulation-frames", i64::MAX.into());
    for i in 1..=256 {
        assert_eq!(pass.next(&node, true), i < 256);
    }
}

struct History {
    size: [u32; 2],
    extent: [u32; 2],
    path: Vec<usize>,
    frame: u32,
    still_frames: u32,
    refinement: Refinement,
    cache_active: bool,
    geometry: [usize; 2],
    lighting: RasterLighting,
    flags: u32,
    clip: [[f32; 4]; 4],
    clip_offset: [f32; 2],
    queues: Option<wave::Queues>,
    continuations: Option<w::Buffer>,
    indirect: Option<[w::Buffer; 2]>,
    signal: [w::TextureView; 2],
    guide: [w::TextureView; 2],
    reservoir: [w::TextureView; 2],
    radiance: [w::Buffer; 2],
}
struct Programs {
    wave: Option<wave::Programs>,
    indirect: Option<[w::ComputePipeline; 2]>,
    trace: w::ComputePipeline,
    columns: Option<dispatch::Columns>,
    secondary: Option<(w::ComputePipeline, dispatch::Columns)>,
    queued: bool,
    filter: w::RenderPipeline,
}
fn tex(binding: u32, view: &w::TextureView) -> w::BindGroupEntry<'_> {
    w::BindGroupEntry {
        binding,
        resource: w::BindingResource::TextureView(view),
    }
}
fn buf(binding: u32, b: &w::Buffer) -> w::BindGroupEntry<'_> {
    w::BindGroupEntry {
        binding,
        resource: b.as_entire_binding(),
    }
}
// Keep the ray query operations in Naga. Only scalar lighting expressions
// are lowered through the existing XRS optimizer at pipeline construction.
#[cfg(xrg_live)]
fn optimize_response(source: &str) -> Result<w::naga::Module, String> {
    use xrg_plans::graph::naga_ir;
    let m = naga_ir::parse_wgsl(source)?;
    let funcs = naga_ir::compile_wgsl(&m, &["ray_fresnel", "ray_attenuation"], false)?;
    let module = funcs.link(m)?;
    if settings().log {
        eprintln!(
            "XRack XRS ray response optimized in {} ns",
            funcs.optimize_ns()
        );
    }
    Ok(module)
}
// Cache and replay share the existing RGBA16F reservoir binding. The two
// planes are side by side, never sampled while their own frame is written.
fn path_history_extent(
    [w, h]: [u32; 2],
    max_side: u32,
    replay: bool,
    cache: bool,
) -> ([u32; 2], bool) {
    let width = w.saturating_mul(1 + u32::from(replay));
    let bytes = u64::from(width)
        .saturating_mul(u64::from(h))
        .saturating_mul(16);
    if cache && width <= max_side && h <= max_side && bytes <= 160 * 1024 * 1024 {
        ([width, h], true)
    } else if replay {
        ([w, h], false)
    } else {
        ([1, 1], false)
    }
}

#[test]
fn path_history_fits_both_planes_or_preserves_replay() {
    assert_eq!(
        path_history_extent([2560, 1440], 8192, true, true),
        ([5120, 1440], true)
    );
    assert_eq!(
        path_history_extent([3840, 2160], 8192, true, true),
        ([3840, 2160], false)
    );
    assert_eq!(
        path_history_extent([2560, 1440], 4096, true, true),
        ([2560, 1440], false)
    );
    assert_eq!(
        path_history_extent([3840, 2160], 4096, false, true),
        ([3840, 2160], true)
    );
    assert_eq!(
        path_history_extent([800, 600], 4096, false, false),
        ([1, 1], false)
    );
}

impl Programs {
    fn new(d: &w::Device, key: ProgramKey, mode: dispatch::Mode) -> Self {
        let ProgramKey {
            multi,
            query,
            shading,
            linear_lights,
            compact,
            fibers,
            tissue,
        } = key;
        let [main, resolve] = native::shaders(multi, query, settings().wave, settings().indirect);
        let shader = |source: String| {
            d.cached_shader_module(w::ShaderModuleDescriptor {
                label: Some("XRack scene ray tracing"),
                source: w::ShaderSource::Wgsl(source.into()),
            })
        };
        #[cfg(xrg_live)]
        let module = if crate::optimization::world_live() {
            match optimize_response(&main) {
                Ok(module) => d.cached_shader_module(w::ShaderModuleDescriptor {
                    label: Some("XRack XRS ray response"),
                    source: w::ShaderSource::Naga(std::borrow::Cow::Owned(module)),
                }),
                Err(e) => {
                    eprintln!("XRack XRS ray response unavailable: {e}");
                    shader(main)
                }
            }
        } else {
            shader(main)
        };
        #[cfg(not(xrg_live))]
        let module = shader(main);
        let queued = mode.queued;
        let columns = mode.columns;
        let build = |phase: u32| {
            d.cached_compute_pipeline(&w::ComputePipelineDescriptor {
                label: Some("XRack ray lighting"),
                module: &module,
                layout: None,
                entry_point: Some(if phase != 0 {
                    "trace_continuations"
                } else if queued {
                    "trace_queued"
                } else if columns.is_some() {
                    "trace_column"
                } else {
                    "trace"
                }),
                compilation_options: w::PipelineCompilationOptions {
                    constants: &[
                        (
                            "PT_ONLY",
                            f64::from(path::enabled() && settings().debug == 0),
                        ),
                        ("PT_LINEAR_LIGHTS", f64::from(linear_lights)),
                        ("PT_TISSUE", f64::from(tissue)),
                        ("PT_FIBERS", f64::from(fibers)),
                        ("PT_PHASE", f64::from(phase)),
                        ("PT_TEXTURES", f64::from(shading.features().textures)),
                        ("PT_OPAQUE", f64::from(shading.opaque())),
                        ("PT_PLAIN", f64::from(shading == path::Shading::Plain)),
                        ("PT_CLEARCOAT", f64::from(shading.features().clearcoat)),
                        ("PT_ANISOTROPY", f64::from(shading.features().anisotropy)),
                        ("PT_SHEEN", f64::from(shading.features().sheen)),
                        ("PT_SMOOTH_SHADOWS", f64::from(settings().smooth_shadows)),
                        ("PT_FILM", f64::from(shading.features().iridescence)),
                        (
                            "PT_REPLAY",
                            f64::from(path::enabled() && settings().path_resample),
                        ),
                    ],
                    ..Default::default()
                },
                cache: None,
            })
        };
        let trace = build(u32::from(compact));
        let secondary = columns.filter(|_| compact).map(|n| {
            let next = build(2);
            let table = dispatch::Columns::new(d, &next, n);
            (next, table)
        });
        let fs = shader(resolve);
        let filter = d.cached_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("XRack ray bilateral resolve"),
            layout: None,
            vertex: w::VertexState {
                module: &fs,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(w::FragmentState {
                module: &fs,
                entry_point: Some("filter_delta"),
                compilation_options: w::PipelineCompilationOptions {
                    constants: &[("PT_TISSUE", f64::from(tissue))],
                    ..Default::default()
                },
                targets: &[Some(w::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(w::BlendState {
                        color: w::BlendComponent {
                            operation: w::BlendOperation::Add,
                            src_factor: w::BlendFactor::One,
                            // Hybrid lighting adds a signed correction. The path
                            // integrator replaces covered pixels with radiance.
                            dst_factor: if path::enabled() && settings().debug == 0 {
                                w::BlendFactor::OneMinusSrcAlpha
                            } else {
                                w::BlendFactor::One
                            },
                        },
                        alpha: w::BlendComponent::REPLACE,
                    }),
                    write_mask: w::ColorWrites::COLOR,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let cfg = settings();
        let indirect = (cfg.indirect
            && cfg.flags & 8 != 0
            && cfg.flags & 32 == 0
            && d.limits().max_storage_buffers_per_shader_stage >= 7)
            .then(|| {
                ["age_radiance", "trace_gi"].map(|entry| {
                    d.cached_compute_pipeline(&w::ComputePipelineDescriptor {
                        label: Some(entry),
                        module: &module,
                        layout: None,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        cache: None,
                    })
                })
            });
        let wave = (cfg.wave
            && indirect.is_none()
            && cfg.flags & !15 == 0
            && cfg.debug == 0
            && d.limits().max_storage_buffers_per_shader_stage >= 6)
            .then(|| wave::Programs::new(d, &module, query));
        Self {
            wave,
            indirect,
            columns: columns.map(|n| dispatch::Columns::new(d, &trace, n)),
            secondary,
            trace,
            queued,
            filter,
        }
    }
}
#[derive(Clone, Copy)]
struct Settings {
    step: u32,
    lod_bias: f64,
    wave: bool,
    indirect: bool,
    stable_slots: bool,
    bounces: u32,
    path_resample: bool,
    path_spatial: bool,
    path_cache: bool,
    path_queue: bool,
    smooth_shadows: bool,
    rr_highlights: bool,
    roulette: bool,
    denoise: bool,
    range: f32,
    flags: u32,
    debug: u32,
    log: bool,
    log_all: bool,
    verify_skin: bool,
    gpu_skin: bool,
    refit: bool,
    static_sah: bool,
    scene_only: bool,
    gbuffer: bool,
    adaptive: bool,
    temporal: bool,
    stabilize: bool,
}
fn settings() -> Settings {
    static CFG: OnceLock<Settings> = OnceLock::new();
    *CFG.get_or_init(|| {
        let number = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u32>().ok());
        let flags = if std::env::var("XRACK_RT_MODE").as_deref() == Ok("path") {
            PATH
        } else {
            std::env::var("XRACK_RT_EFFECTS").map_or(15, |s| {
                s.split(',').fold(0, |b, v| {
                    b | match v.trim() {
                        "shadow" => 1,
                        "ao" => 2,
                        "reflection" => 4,
                        "gi" => 8,
                        "direct" => 16,
                        "path" => 32,
                        _ => 0,
                    }
                })
            })
        };
        let debug = *DEBUG.get_or_init(|| {
            std::env::var("XRACK_RT_DEBUG")
                .ok()
                .as_deref()
                .and_then(debug_channel)
                .unwrap_or(0)
        });
        Settings {
            lod_bias: std::env::var("XRACK_RT_LOD_BIAS")
                .ok()
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|x| x.is_finite() && *x > 0.)
                .unwrap_or(1.)
                .clamp(0.125, 16.0),
            indirect: std::env::var("XRACK_RT_RESTIR_GI").as_deref() == Ok("1"),
            wave: std::env::var("XRACK_RT_WAVEFRONT").as_deref() == Ok("1"),
            roulette: std::env::var("XRACK_PT_ROULETTE").as_deref() != Ok("0"),
            path_resample: matches!(
                std::env::var("XRACK_PT_RESTIR").as_deref(),
                Ok("1" | "spatial")
            ),
            path_spatial: std::env::var("XRACK_PT_RESTIR").as_deref() == Ok("spatial"),
            path_cache: std::env::var("XRACK_PT_CACHE").as_deref() != Ok("0"),
            path_queue: std::env::var("XRACK_PT_QUEUE").as_deref() == Ok("1"),
            smooth_shadows: std::env::var("XRACK_PT_SMOOTH_SHADOWS").as_deref() != Ok("0"),
            rr_highlights: std::env::var("XRACK_DLSS_RR_HIGHLIGHTS").as_deref() != Ok("0"),
            bounces: number("XRACK_PT_BOUNCES").unwrap_or(3).clamp(1, 8),
            denoise: std::env::var("XRACK_PT_DENOISE").as_deref() != Ok("0"),
            stable_slots: std::env::var("XRACK_RT_SLOTS").as_deref() == Ok("1"),
            step: number("XRACK_RT_STRIDE")
                .unwrap_or(if flags & PATH != 0 { 1 } else { 2 })
                .clamp(1, 4),
            range: number("XRACK_RT_DISTANCE").unwrap_or(250).clamp(1, 100000) as f32,
            flags,
            debug,
            log: std::env::var_os("XRACK_RT_STATS").is_some(),
            log_all: std::env::var("XRACK_RT_STATS").as_deref() == Ok("all"),
            verify_skin: std::env::var("XRACK_RT_VERIFY_SKIN").as_deref() == Ok("1"),
            gpu_skin: std::env::var("XRACK_RT_GPU_SKIN").as_deref() != Ok("0"),
            refit: std::env::var("XRACK_RT_REFIT").as_deref() != Ok("0"),
            static_sah: std::env::var("XRACK_RT_BVH").as_deref() != Ok("median"),
            scene_only: std::env::var("XRACK_RT_SCENE_ONLY").as_deref() == Ok("1"),
            gbuffer: std::env::var("XRACK_RT_GBUFFER").as_deref() != Ok("0"),
            adaptive: std::env::var("XRACK_RT_ADAPTIVE").as_deref() != Ok("0"),
            stabilize: std::env::var("XRACK_RT_STABILIZE").as_deref() == Ok("1"),
            temporal: std::env::var("XRACK_RT_TEMPORAL").as_deref() != Ok("0")
                && (flags & PATH == 0 || std::env::var("XRACK_PT_DENOISE").as_deref() != Ok("0")),
        }
    })
}
pub(super) fn lod_bias() -> f64 {
    settings().lod_bias
}
pub(super) fn trace_size(size: [u32; 2]) -> [u32; 2] {
    size.map(|n| n.div_ceil(settings().step))
}
pub(super) fn needs_surface() -> bool {
    let cfg = settings();
    cfg.gbuffer && cfg.debug != 5 && cfg.flags != 0
}
pub(super) fn needs_material() -> bool {
    path::enabled() || super::upscaler::rr_requested()
}
impl Trace {
    /// Logical owned queue/history bytes, excluding driver acceleration structures.
    pub(super) fn working_bytes(&self) -> (u64, u64) {
        let Some(h) = &self.history else {
            return (0, 0);
        };
        let queues = h.queues.as_ref().map_or(0, wave::Queues::bytes)
            + h.continuations.as_ref().map_or(0, w::Buffer::size);
        let textures = h
            .signal
            .iter()
            .chain(&h.guide)
            .chain(&h.reservoir)
            .map(|v| {
                let t = v.texture();
                u64::from(t.width()) * u64::from(t.height()) * 8
            })
            .sum::<u64>();
        let buffers = h
            .radiance
            .iter()
            .chain(h.indirect.iter().flatten())
            .map(w::Buffer::size)
            .sum::<u64>();
        let maps = self
            .scene
            .gpu
            .as_ref()
            .and_then(|gpu| gpu.path_maps.as_ref())
            .map_or(0, w::Buffer::size);
        (queues, textures + buffers + maps)
    }
    pub(super) fn motion(
        &mut self,
        path: &[usize],
    ) -> std::rc::Rc<std::cell::RefCell<super::motion::MotionHistory>> {
        if self.recorded || self.history.as_ref().is_none_or(|h| h.path != path) {
            self.motion = None;
        }
        self.motion.get_or_insert_with(Default::default).clone()
    }
    // The next frame may be drawing a cached viewport. Only bypass the
    // cache for the owner still accumulating, before its new trace pass.
    pub(super) fn requests_sample(&self, path: &[usize]) -> bool {
        !self.recorded && self.refining && self.history.as_ref().is_some_and(|h| h.path == path)
    }

    fn record(
        &mut self,
        d: &w::Device,
        e: &mut w::CommandEncoder,
        input: Inputs<'_>,
        stats: &mut SceneDrawStats,
        cache: &mut ProgramCache,
    ) -> Option<GuideOutput> {
        let Inputs {
            material_inputs,
            node,
            owner: _,
            capture,
            rr,
            queue,
            color,
            depth,
            camera,
            clip_offset,
            objects,
            lighting,
            screen,
            path,
            motion,
        } = input;
        let inv = camera.inverse_reversed_clip_rows()?;
        let cfg = settings();
        let FrameLights {
            state: lighting,
            buffer: scene_lights,
        } = lighting;
        let lights = &lighting.lights;
        let flags = if cfg.debug == 0 {
            lighting.remaining(cfg.flags, screen, camera.layer_mask())
        } else {
            cfg.flags
        };
        if color.texture().format() != HDR_FORMAT
            || d.limits().max_storage_buffers_per_shader_stage < 5
            || d.limits().max_storage_textures_per_shader_stage < 3
            || !d.features().contains(w::Features::EXPERIMENTAL_RAY_QUERY)
                && backend() == Backend::Query
            || flags == 0
        {
            self.history = None;
            return None;
        }
        let size = [color.texture().width(), color.texture().height()];
        let extent = size.map(|n| n.div_ceil(cfg.step));
        let surface = capture.map(|s| &s.view);
        let material = capture.and_then(|s| s.material.as_ref());
        // The material pass and camera ray both sample the pixel center.
        // Main-pass MSAA sample zero may hit a different strand or the wall
        // behind it. Only use the paired depth on a matching path grid.
        let depth = capture
            .filter(|s| {
                flags == PATH
                    && cfg.debug == 0
                    && s.material.is_some()
                    && s.depth.view.texture().size() == color.texture().size()
            })
            .map_or(depth, |s| &s.depth.view);
        let multi = depth.texture().sample_count() > 1;
        let rr = rr && material.is_some() && cfg.step == 1 && cfg.debug == 0 && !cfg.wave;
        let path_resample = cfg.path_resample && cfg.temporal && flags == PATH && cfg.debug == 0;
        let spatial = path_resample && cfg.path_spatial;
        let cache_requested = rr
            && motion.is_some()
            && surface.is_some()
            && cfg.path_cache
            && cfg.temporal
            && cfg.denoise
            && flags == PATH
            && cfg.debug == 0
            && cfg.step == 1;
        let (path_extent, cache_allocated) = path_history_extent(
            extent,
            d.limits().max_texture_dimension_2d,
            path_resample,
            cache_requested,
        );
        let path_cache = cache_allocated;
        // Separate viewport encodes may be submitted together. Never mutate
        // an acceleration structure still referenced by an unsubmitted view.
        let repeated = self.recorded;
        if repeated || self.history.as_ref().is_some_and(|h| h.path != path) {
            self.refining = false;
            self.scene = Default::default();
            self.history = None;
        }
        self.recorded = true;
        if !self.scene.sync(d, queue, e, objects, camera, cfg.range) {
            self.history = None;
            return None;
        }
        let Some(gpu) = &self.scene.gpu else {
            return None;
        };
        let query = gpu.top.is_some();
        stats.ray_frames += 1;
        stats.ray_instances += self.scene.count() as u64;
        stats.ray_triangles += self.scene.triangles as u64;
        stats.ray_mesh_builds += self.scene.rebuilt as u64;
        stats.ray_gpu_poses += self.scene.skinned as u64;
        stats.ray_blas_refits += self.scene.refits as u64;
        stats.ray_tlas_refits += u64::from(self.scene.top_refit);
        stats.ray_tree_upload_bytes += self.scene.tree_upload_bytes;
        stats.ray_updated_nodes += self.scene.updated_nodes;
        stats.ray_budget_skips += self.scene.dropped as u64;
        // light_eval.wgsl visits every light in order for counts up to
        // sixteen. Elide the cluster decoder for those exact same lists.
        let linear_lights = flags == PATH && cfg.debug == 0 && lights.len() <= 16;
        let mode =
            *cache.dispatch[usize::from(query)].get_or_init(|| dispatch::Mode::select(d, query));
        // Separate costly indirect shading from the camera work even
        // without RR. The plain shader saves more by skipping the worklist.
        let filtered_grid = !rr
            && gpu.shading != path::Shading::Plain
            && query
            && flags == PATH
            && cfg.debug == 0
            && cfg.step == 1
            && material.is_some()
            && surface.is_some();
        let work = mode.work_bytes(extent, path_cache || filtered_grid, path_resample);
        let split_paths = work.is_some();
        // FXC can spend over a minute compiling one portable path
        // variant. Reuse a layered program when changing DX12 materials.
        // Only the program key changes. Sparse records and history use
        // the real material set. Do not query adapter info on every frame.
        let shared = !query
            && flags == PATH
            && cfg.debug == 0
            && *cache.shared_layers.get_or_init(|| {
                match std::env::var("XRACK_PT_SHARED_LAYERS").as_deref() {
                    Ok("0") => false,
                    Ok("1") => true,
                    _ => d.adapter_info().backend == w::Backend::Dx12,
                }
            });
        // Uniform profiles can be hit outside the material capture.
        // A strand axis alone needs no brush UV or tangent decoder.
        let profiles = flags == PATH && (surface.is_some() || gpu.path_maps.is_some());
        let key = ProgramKey {
            shading: gpu.shading.program(shared),
            tissue: profiles && gpu.tissue,
            fibers: profiles && gpu.fibers,
            multi,
            query,
            linear_lights,
            compact: split_paths,
        };
        let pipeline = cache.pipelines.entry(key).or_insert_with(|| {
            #[cfg(not(target_family = "wasm"))]
            let start = cfg.log.then(std::time::Instant::now);
            let program = Box::new(Programs::new(d, key, mode));
            #[cfg(not(target_family = "wasm"))]
            if let Some(start) = start {
                eprintln!(
                    "XRack ray program build_ms={:.2} shared_layers={shared} key={key:?}",
                    start.elapsed().as_secs_f64() * 1000.
                );
            }
            program
        });
        let clip = camera.clip_rows();
        if self.history.as_ref().is_none_or(|h| {
            h.path != path
                || h.size != size
                || h.extent != extent
                || h.cache_active != path_cache
                || h.continuations.is_some() != split_paths
        }) {
            let alloc = |label, extent: [u32; 2]| {
                d.create_texture(&w::TextureDescriptor {
                    label: Some(label),
                    size: w::Extent3d {
                        width: extent[0],
                        height: extent[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage: w::TextureUsages::STORAGE_BINDING | w::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
            };
            self.history = Some(History {
                size,
                extent,
                clip,
                clip_offset,
                path: path.to_vec(),
                frame: 0,
                still_frames: 0,
                refinement:Refinement::default(),
                cache_active:path_cache,
                geometry: [0; 2],
                lighting: RasterLighting::default(),
                flags,
                radiance: std::array::from_fn(|_| {
                    d.create_buffer(&w::BufferDescriptor {
                        label: Some("Ray world radiance history"),
                        size: 4 * 262144,
                        usage: w::BufferUsages::STORAGE | w::BufferUsages::COPY_DST | w::BufferUsages::COPY_SRC,
                        mapped_at_creation: false,
                    })
                }),
                continuations: work.map(|bytes|dispatch::workspace(d,bytes)),
                queues: pipeline
                    .wave
                    .as_ref()
                    .and_then(|_| wave::Queues::new(d, extent)),
                indirect: pipeline.indirect.as_ref().and_then(|_| {
                    let discrete = query && d.adapter_info().device_type == w::DeviceType::DiscreteGpu;
                    let size = gi_history_bytes(extent, &d.limits(), discrete);
                    if cfg.log && size.is_none() {
                        eprintln!("XRack ReSTIR GI history exceeds the device or memory budget at {extent:?}, using single-sample GI");
                    }
                    size.map(|bytes| {
                        std::array::from_fn(|_| {
                            d.create_buffer(&w::BufferDescriptor {
                                label: Some("Indirect lighting reservoirs"),
                                size: bytes,
                                usage: w::BufferUsages::STORAGE,
                                mapped_at_creation: false,
                            })
                        })
                    })
                }),
                signal: std::array::from_fn(|_| alloc("Ray history", extent)),
                guide: std::array::from_fn(|_| alloc("Ray geometric history", extent)),
                reservoir: std::array::from_fn(|_| {
                    alloc(
                        "Light reservoir",
                        if cfg.flags & 16 != 0 || cfg.debug == 6 {extent} else {path_extent},
                    )
                }),
            });
        }
        let Some(h) = self.history.as_mut() else {
            return None;
        };
        // Reprojection checks the receiver, not the visibility of its light
        // paths. A moving door can invalidate a stationary floor's irradiance.
        let lighting_changed = h.lighting != *lighting;
        let light_history = if rr && flags == PATH && lighting_changed {
            h.lighting.history_for(lighting)
        } else {
            LightHistory::Reuse
        };
        let light_motion = if rr
            && flags == PATH
            && cfg.rr_highlights
            && lighting_changed
            && light_history != LightHistory::Cut
        {
            h.lighting.directional_motion(lighting, camera.layer_mask())
        } else {
            0.
        };
        let light_cut = population_cut(h.lighting.lights.len(), lights.len());
        if lighting_changed {
            h.lighting.lights.clone_from(lights);
            h.lighting.mapped.clone_from(&lighting.mapped);
            h.lighting.occlusion = lighting.occlusion;
            h.lighting.ambient = lighting.ambient;
            h.lighting.fog = lighting.fog;
            h.lighting.background = lighting.background;
            h.lighting.probe.clone_from(&lighting.probe);
        }
        // A changing number of attack effects is normal in an RTS.
        // Discard long accumulation on every change, but allow short
        // reprojection with per-pixel rejection after small edits.
        let geometry = [self.scene.count(), self.scene.triangles];
        let moving =
            self.scene.changed || lighting_changed || (flags & PATH != 0 && h.clip != clip);
        // Live textures and native material overrides can invalidate
        // secondary rays while leaving the mesh and light counts unchanged.
        let single_sample = retained_world_sample(node, material_inputs.world, flags)
            && motion.is_none()
            && !cfg.indirect
            && !cfg.stabilize;
        let inputs_changed = self.material_inputs != material_inputs;
        self.material_inputs = material_inputs;
        let cut = inputs_changed
            || light_cut
            || (flags & PATH != 0 && self.scene.layer_edit)
            || h.geometry
                .into_iter()
                .zip(geometry)
                .any(|(a, b)| population_cut(a, b));
        // An animated character should not invalidate the whole room. Only
        // allow a bounded color history here. Keep the visibility queries live
        // and do not carry reservoirs through an untracked pose change.
        let stabilized = cfg.stabilize && flags & PATH == 0 && cfg.debug == 0;
        let pose_history = stabilized
            && cfg.temporal
            && !lighting_changed
            && geometry == h.geometry
            && self.scene.skinned > 0
            && surface.is_some();
        let short_history =
            !cut && (pose_history || flags & PATH != 0 && cfg.denoise && motion.is_some());
        // A room replacement can preserve the lens and camera transform.
        // Pass the same discontinuity to RR even in that case.
        let reset = flags != h.flags || cut || light_history == LightHistory::Cut;
        // Keep sampling new paths and supplying motion to RR when a moving
        // beam only invalidates the short-lived indirect cache.
        let temporal = cfg.temporal && !single_sample && light_history != LightHistory::Refresh;
        if single_sample || reset || (moving && !short_history) {
            h.frame = 0;
        }
        h.geometry = geometry;
        h.flags = flags;
        h.still_frames = if moving || h.frame == 0 {
            0
        } else {
            (h.still_frames + 1).min(1023)
        };
        let resample = flags & GI != 0 && h.indirect.is_some();
        let curr = (h.frame & 1) as usize;
        if cfg.log && (cfg.log_all || h.frame < 2 || h.frame.is_multiple_of(30)) {
            eprintln!(
                "XRack RT backend={} frame={} pixels={}x{} meshes={} triangles={} instances={} rebuilt={} skin={} refits={} top_refit={} slots={} skipped={} lights={} motion={} gbuffer={} adaptive={} wave={} lod_bias={} restir_gi={} active_effects={flags} pose_reuse={} morph_skin={}",
                if query { "query" } else { "compute" },
                h.frame,
                extent[0],
                extent[1],
                self.scene.mesh_count(),
                self.scene.triangles,
                self.scene.count(),
                self.scene.rebuilt,
                self.scene.skinned,
                self.scene.refits,
                self.scene.top_refit,
                self.scene.top_slots,
                self.scene.dropped,
                lights.len(),
                motion.is_some(),
                surface.is_some(),
                cfg.adaptive && !rr,
                h.queues.is_some(),
                cfg.lod_bias,
                resample,
                self.scene.reused_poses,
                self.scene.morph_poses
            );
        }
        let mut u = Vec::new();
        floats(&mut u, inv.into_iter().flatten());
        floats(&mut u, h.clip.into_iter().flatten());
        floats(&mut u, clip.into_iter().flatten());
        floats(
            &mut u,
            [
                size[0] as f32,
                size[1] as f32,
                cfg.step as f32,
                h.frame as f32,
            ],
        );
        // Path lighting binds the complete forward light buffer. The
        // compact legacy list is only needed for hybrid rays and debug.
        let compact = flags != PATH || cfg.debug != 0;
        let sun = lights
            .iter()
            .filter(|l| compact && l.layers & camera.layer_mask() != 0)
            .find_map(|l| match l.source {
                SceneLightSource::Directional { toward_light }
                    if l.casts_shadow || flags & PATH != 0 =>
                {
                    Some((toward_light, l.radiance))
                }
                _ => None,
            });
        floats(&mut u, sun.map_or([0., 1., 0.], |v| v.0));
        floats(&mut u, [f32::from(u8::from(sun.is_some()))]);
        let mut points = [[0.; 4]; 64];
        let mut n = 0;
        for (_, l) in lights.iter().enumerate().filter(|(slot, l)| {
            compact
                && l.layers & camera.layer_mask() != 0
                && (flags & PATH != 0 || !lighting.mapped[*slot])
        }) {
            if let SceneLightSource::Point {
                position,
                inverse_range_squared,
            } = l.source
            {
                points[2 * n] = [position[0], position[1], position[2], inverse_range_squared];
                points[2 * n + 1] = [l.radiance[0], l.radiance[1], l.radiance[2], 0.];
                n += 1;
                if n == 32 {
                    break;
                }
            }
        }
        floats(
            &mut u,
            [gpu.roots as f32, flags as f32, cfg.debug as f32, n as f32],
        );
        floats(
            &mut u,
            [
                cfg.range,
                f32::from(u8::from(camera.reverse_depth())),
                f32::from(u8::from(motion.is_some())),
                (u32::from(surface.is_some())
                    | u32::from(cfg.adaptive && !rr) << 1
                    | u32::from(temporal) << 2
                    | u32::from(resample) << 3
                    | u32::from(flags & PATH != 0 && cfg.denoise && !rr) << 4
                    | u32::from(moving) << 5
                    | u32::from(stabilized) << 6
                    | u32::from(rr) << 7
                    | cfg.bounces << 8
                    | h.still_frames << 12) as f32,
            ],
        );
        floats(&mut u, points.into_iter().flatten());
        // Only the built-in temporal path filter consumes the jitter delta.
        // RR and reservoir replay keep their own sample correspondence.
        let shift = if !rr
            && flags == PATH
            && !path_resample
            && cfg.step == 1
            && cfg.debug == 0
            && cfg.denoise
            && temporal
            && motion.is_some()
            && h.frame > 0
        {
            path::history_shift(h.clip_offset, clip_offset)
        } else {
            None
        };
        let emitters = path::append_emitters(&mut u, &self.scene, h.frame, shift);
        floats(
            &mut u,
            [
                f32::from(path_resample) + f32::from(spatial),
                f32::from(cfg.roulette),
                f32::from(path_cache) * (1. + f32::from(cfg.log_all)),
            ],
        );
        let opaque = path_cache
            && !self
                .scene
                .visible_instances()
                .any(|(o, _, _)| o.mesh.transmission_blur().is_some());
        floats(&mut u, [f32::from(material.is_some()) + f32::from(opaque)]);
        floats(&mut u, lighting.background);
        // Binding 11 is a read-only cache in hybrid mode and the sparse
        // material table in path mode. These passes are mutually exclusive.
        let maps = gpu
            .path_maps
            .as_ref()
            .filter(|_| flags == PATH && cfg.debug == 0);
        floats(&mut u, [f32::from(maps.is_some())]);
        let probe = lighting.probe.as_ref()?;
        for axis in probe.orientation {
            floats(&mut u, axis);
            floats(&mut u, [probe.intensity]);
        }
        floats(&mut u, lighting.fog.into_iter().flatten());
        floats(&mut u, camera.depth_row());
        stats.ray_motion_frames += u64::from(motion.is_some());
        stats.ray_history_frames += u64::from(h.frame > 0 && temporal);
        if flags & PATH != 0 {
            stats.path_frames += 1;
            stats.path_bounces = cfg.bounces;
            stats.path_emitters += emitters as u64;
            stats.path_denoised_frames += u64::from(cfg.denoise && !rr);
        }
        if cfg.log && flags & PATH != 0 && (cfg.log_all || h.frame == 0) {
            if h.frame == 0 {
                eprintln!(
                    "XRack PT materials={:?} linear_lights={linear_lights}",
                    gpu.shading
                );
            }
            eprintln!(
                "XRack PT spp=1 bounces={} emitters={} denoise={} history={} rr={} restir_pt={path_resample} spatial={spatial} indirect_cache={path_cache} queue={} roulette={} map_bytes={}",
                cfg.bounces,
                emitters,
                cfg.denoise && !rr,
                h.frame,
                rr,
                pipeline.queued,
                cfg.roulette,
                maps.map_or(0, w::Buffer::size)
            );
        }
        let params = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Ray shading inputs"),
            contents: &u,
            usage: w::BufferUsages::UNIFORM,
        });
        let accel = if let Some(t) = &gpu.top {
            w::BindGroupEntry {
                binding: 3,
                resource: t.as_binding(),
            }
        } else {
            buf(3, &gpu.tree)
        };
        e.clear_buffer(&h.radiance[curr], 0, None);
        let inputs = [
            buf(0, &params),
            buf(1, &gpu.rows),
            buf(2, &gpu.faces),
            accel,
            tex(4, depth),
            tex(5, color),
            tex(6, &h.signal[1 - curr]),
            tex(7, &h.signal[curr]),
            tex(8, motion.unwrap_or(color)),
            tex(9, &h.reservoir[1 - curr]),
            tex(10, &h.reservoir[curr]),
            buf(11, maps.unwrap_or(&h.radiance[1 - curr])),
            buf(12, &h.radiance[curr]),
            tex(13, surface.unwrap_or(color)),
            tex(14, &h.guide[1 - curr]),
            tex(15, &h.guide[curr]),
        ];
        if resample && let (Some([age, trace]), Some(gi)) = (&pipeline.indirect, &h.indirect) {
            if h.frame > 0 {
                let group = d.create_bind_group(&w::BindGroupDescriptor {
                    label: Some("Ray cache history"),
                    layout: &age.get_bind_group_layout(0),
                    entries: &[buf(11, &h.radiance[1 - curr]), buf(12, &h.radiance[curr])],
                });
                let mut pass = crate::viewport_gpu_timing::compute_pass(
                    e,
                    &w::ComputePassDescriptor {
                        label: Some("Ray cache expiry"),
                        ..Default::default()
                    },
                );
                pass.set_pipeline(age);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups((h.radiance[curr].size() / 4).div_ceil(128) as u32, 1, 1);
            }
            let mut entries = inputs.to_vec();
            entries.extend([buf(20, &gi[1 - curr]), buf(21, &gi[curr])]);
            let group = d.create_bind_group(&w::BindGroupDescriptor {
                label: Some("GI resampling"),
                layout: &trace.get_bind_group_layout(0),
                entries: &entries,
            });
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                e,
                &w::ComputePassDescriptor {
                    label: Some("Ray indirect resampling"),
                    ..Default::default()
                },
            );
            pass.set_pipeline(trace);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(extent[0].div_ceil(8), extent[1].div_ceil(8), 1);
        } else if let (Some(program), Some(q)) = (&pipeline.wave, &h.queues) {
            program.record(d, e, extent, &inputs, q);
            stats.ray_wave_frames += 1;
            if cfg.log_all {
                q.read_counts(d, e, h.frame);
            }
        } else {
            let mut entries = inputs.to_vec();
            entries.extend([
                buf(26, scene_lights),
                tex(24, &probe.view),
                w::BindGroupEntry {
                    binding: 25,
                    resource: w::BindingResource::Sampler(&probe.sampler),
                },
            ]);
            entries.extend([
                tex(22, material.map_or(color, |m| &m[0])),
                tex(23, material.map_or(color, |m| &m[1])),
            ]);
            dispatch::record(
                d,
                e,
                pipeline,
                extent,
                &entries,
                h.continuations.as_ref(),
                cfg.log && h.frame == 0,
            );
        }
        if path_cache && cfg.log_all {
            path::audit(d, e, &h.radiance[curr], h.frame);
        }
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Ray filter"),
            layout: &pipeline.filter.get_bind_group_layout(0),
            entries: &[
                buf(0, &params),
                tex(1, &h.signal[curr]),
                tex(2, depth),
                tex(3, &h.guide[curr]),
                tex(4, material.map_or(&h.guide[curr], |m| &m[0])),
            ],
        });
        let mut pass = crate::viewport_gpu_timing::render_pass(
            e,
            &w::RenderPassDescriptor {
                label: Some("Ray reconstruction and composite"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Load,
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        pass.set_pipeline(&pipeline.filter);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        // Only the first encode for this owner can advance its history.
        // Other owners have their own finite refinement counters.
        self.refining = !repeated
            && flags == PATH
            && cfg.debug == 0
            && cfg.denoise
            && temporal
            && h.refinement.next(node, moving || reset);
        h.frame = if single_sample {
            0
        } else {
            h.frame.wrapping_add(1)
        };
        h.clip = clip;
        h.clip_offset = clip_offset;
        stats.ray_query_frames += u64::from(query);
        rr.then(|| GuideOutput {
            hits: h.guide[curr].clone(),
            reset,
            light_motion,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene3d::screen_lighting::{IndirectSettings, ReflectionSettings, ScreenSettings};
    use xrack_runtime::{Node, Value};

    #[test]
    fn a_door_invalidates_a_room_but_one_projectile_does_not_clear_an_army() {
        assert!(population_cut(6, 7));
        assert!(population_cut(7, 6));
        assert!(population_cut(800, 1200));
        assert!(!population_cut(800, 801));
        assert!(!population_cut(0, 0));
    }
    #[test]
    fn only_implicit_hybrid_world_redraws_use_the_same_sample() {
        let mut node = Node::new("SceneView3D", None);
        let flags = SHADOW | GI | AO;
        assert!(!retained_world_sample(&node, true, flags));
        node.set_property("cache-rendering", Value::Bool(true));
        assert!(retained_world_sample(&node, true, flags));
        assert!(!retained_world_sample(&node, false, flags));
        assert!(!retained_world_sample(&node, true, PATH));
        for name in ["temporal-aa", "ray-tracing"] {
            node.set_property(name, Value::Bool(true));
            assert!(!retained_world_sample(&node, true, flags));
            node.set_property(name, Value::Bool(false));
        }
        node.set_property("progressive-aa", Value::Int(4));
        assert!(!retained_world_sample(&node, true, flags));
    }
    #[test]
    fn scene_only_uses_the_authored_view_flag_without_changing_device_policy() {
        for native in [false, true] {
            for mode in [
                Backend::Default,
                Backend::Auto,
                Backend::Compute,
                Backend::Query,
                Backend::Off,
            ] {
                let mut node = Node::new("SceneView3D", None);
                let inherited = mode != Backend::Off && (mode != Backend::Default || native);
                assert_eq!(view_enabled(&node, mode, native, false), inherited);
                assert!(!view_enabled(&node, mode, native, true));
                for requested in [true, false] {
                    node.set_property("ray-tracing", Value::Bool(requested));
                    for scene_only in [false, true] {
                        assert_eq!(
                            view_enabled(&node, mode, native, scene_only),
                            requested && mode != Backend::Off
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn raster_and_ray_effects_share_one_owner_per_channel() {
        let mut node = Node::new("SceneView3D", None);
        node.set_property("screen-space-global-illumination", Value::Bool(true));
        node.set_property("screen-space-reflections", Value::Bool(true));
        let screen = |n: &Node| ScreenSettings {
            indirect: IndirectSettings::from_node(n),
            reflection: ReflectionSettings::from_node(n),
        };
        let mut raster = RasterLighting::default();
        assert_eq!(raster.remaining(15, screen(&node), !0), 0);
        node.set_property("ssgi-strength", Value::Float(0.));
        assert_eq!(raster.remaining(15, screen(&node), !0), GI);
        node.set_property("ssgi-occlusion", Value::Float(0.));
        assert_eq!(raster.remaining(15, screen(&node), !0), GI | AO);
        node.set_property("ssr-strength", Value::Float(0.));
        raster.occlusion = true;
        assert_eq!(raster.remaining(15, screen(&node), !0), GI | REFLECTION);
        assert_eq!(raster.remaining(15 | PATH, screen(&node), !0), PATH);
    }
}

/// A query counter alone does not prove a retained acceleration structure
/// still yields visible hits in subsequent submissions.
#[cfg(all(test, any(target_vendor = "apple", target_os = "windows")))]
#[test]
fn native_path_keeps_stationary_objects_visible() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os("XRACK_STATIONARY_CHILD").is_none() {
        let api = w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
        let Ok(adapter) = pollster::block_on(api.request_adapter(&Default::default())) else {
            return Ok(());
        };
        if native::query_blocker(&adapter).is_some() {
            return Ok(());
        }
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "native_path_keeps_stationary_objects_visible",
                "--nocapture",
            ])
            .env("XRACK_STATIONARY_CHILD", "1")
            .env("XRACK_RAY_TRACING", "query")
            .env("XRACK_RT_MODE", "path")
            .env("XRACK_RT_DEBUG", "off")
            .status()?;
        assert!(result.success());
        return Ok(());
    }
    #[cfg(windows)]
    if let Some(path) = option_env!("XRACK_TEST_WARP_DLL") {
        super::windows_test::load_warp(path)?;
    }
    use xrack_runtime::{
        Color, Length, Node, RecordList, RecordValue, Value, scene3d::record_objects,
    };
    let mut gpu = pollster::block_on(crate::Renderer::new(
        w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let props = [
        ("id", Value::String("sphere".into())),
        ("mesh", Value::String("primitive:sphere".into())),
        ("x", Value::Float(0.)),
        ("y", Value::Float(0.)),
        ("z", Value::Float(0.)),
        ("scale-x", Value::Float(3.)),
        ("scale-y", Value::Float(3.)),
        ("scale-z", Value::Float(3.)),
        ("yaw", Value::Float(0.)),
        ("pitch", Value::Float(0.)),
        ("roll", Value::Float(0.)),
        ("color", Value::Color(Color(0xf88a48ff))),
    ];
    let row = RecordValue::new(
        "Object",
        props.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    );
    let model = record_objects(&RecordList::new("Object", vec![row]), |_| None, |_| None);
    let mut scene = Node::new("Window", None);
    let mut view = Node::new("SceneView3D", None);
    // Limit software ray dispatches on WARP while checking the same four
    // submissions, camera aspect ratio and minimum number of changed channels.
    let info = gpu.device.adapter_info();
    let native = gpu
        .device
        .features()
        .contains(w::Features::EXPERIMENTAL_RAY_QUERY);
    assert!(native);
    gpu.device.set_device_lost_callback(|reason, message| {
        eprintln!("Stationary ray test device lost: {reason:?} {message}");
    });
    let (width, height) =
        if info.backend == w::Backend::Dx12 && info.device_type == w::DeviceType::Cpu {
            (64, 36)
        } else {
            (320, 180)
        };
    view.properties
        .insert("width", Length(f64::from(width)).into());
    view.properties
        .insert("height", Length(f64::from(height)).into());
    view.properties.insert("model", Value::SceneObjects(model));
    view.properties.insert("ray-tracing", Value::Bool(false));
    scene.children.push(view);
    #[cfg(windows)]
    let device = gpu.device.clone();
    let mut draw = |scene: &Node| {
        gpu.snapshot(
            scene,
            width,
            height,
            1.,
            &xrack_layout::Interaction::default(),
        )
    };
    eprintln!(
        "Stationary object on {:?} {} at {width}x{height}",
        info.backend, info.name
    );
    let base = draw(&scene)?.rgba;
    scene.children[0].set_property("ray-tracing", Value::Bool(true));
    for step in 0..4 {
        eprintln!("Path frame {step}, native query={native}");
        let pixels = draw(&scene)
            .inspect_err(|_| {
                #[cfg(windows)]
                // SAFETY: Read only the removal reason from the live device.
                // Its HAL guard stays in scope for the duration of the call.
                unsafe {
                    if let Some(device) = device.as_hal::<w::hal::api::Dx12>() {
                        eprintln!(
                            "D3D12 removal reason: {:?}",
                            device.raw_device().GetDeviceRemovedReason()
                        );
                    }
                }
            })?
            .rgba;
        let changed = pixels
            .iter()
            .zip(&base)
            .filter(|(x, y)| x.abs_diff(**y) > 3)
            .count();
        eprintln!("Frame {step} changed {changed} channels");
        assert!(changed > 100, "frame {step}, changed {changed}");
    }
    assert_eq!(gpu.scene_draw_stats().path_frames, 4);
    Ok(())
}
