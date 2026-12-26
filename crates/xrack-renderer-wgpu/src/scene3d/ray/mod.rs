//! Optional scene queries. Off does not allocate attachments or enable wgpu extensions.
#[cfg(target_vendor = "apple")]
mod metal;
pub(crate) mod native;
mod scene;
mod skin;
mod wave;
use super::{HDR_FORMAT, SceneCamera, SceneDrawStats, SceneObject};
use scene::{Scene, floats};
use std::sync::OnceLock;
use wgpu::{self as w, util::DeviceExt};
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::scene3d::{SceneLight, SceneLightSource};

#[derive(Clone, Copy, PartialEq)]
enum Backend {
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
        _ => Backend::Off,
    })
}
pub(super) fn enabled() -> bool {
    backend() != Backend::Off
}
pub(crate) async fn device(
    adapter: &w::Adapter,
    standard: w::DeviceDescriptor<'_>,
) -> Result<(w::Device, w::Queue), String> {
    if matches!(backend(), Backend::Auto | Backend::Query) {
        let mut desc = standard.clone();
        if native::request(&mut desc, adapter) {
            match adapter.request_device(&desc).await {
                Ok(pair) => return Ok(pair),
                Err(err) if backend() == Backend::Query => return Err(err.to_string()),
                Err(err) => eprintln!("XRack Ray Query unavailable ({err}), using compute BVH"),
            }
        } else if backend() == Backend::Query {
            return Err("Ray Query is not supported by the selected adapter".into());
        }
    }
    adapter
        .request_device(&standard)
        .await
        .map_err(|e| format!("GPU device creation failed: {e}"))
}
pub(super) struct Inputs<'a> {
    pub surface: Option<&'a w::TextureView>,
    pub queue: &'a w::Queue,
    pub color: &'a w::TextureView,
    pub depth: &'a w::TextureView,
    pub camera: SceneCamera,
    pub objects: &'a [SceneObject],
    pub lights: &'a [SceneLight],
    pub path: &'a [usize],
    pub motion: Option<&'a w::TextureView>,
}
#[derive(Default)]
pub(super) struct View {
    recorded: bool,
    scene: Scene,
    pipelines: [Option<Programs>; 2],
    history: Option<History>,
}
struct History {
    size: [u32; 2],
    extent: [u32; 2],
    path: Vec<usize>,
    frame: u32,
    lights: Vec<SceneLight>,
    clip: [[f32; 4]; 4],
    queues: Option<wave::Queues>,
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
#[cfg(all(xrg_experiment, xrg_live))]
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
impl Programs {
    fn new(d: &w::Device, multi: bool, query: bool) -> Self {
        let [main, resolve] = native::shaders(multi, query, settings().wave, settings().indirect);
        let shader = |source: String| {
            d.cached_shader_module(w::ShaderModuleDescriptor {
                label: Some("XRack scene ray tracing"),
                source: w::ShaderSource::Wgsl(source.into()),
            })
        };
        #[cfg(all(xrg_experiment, xrg_live))]
        let module =
            if xrg_plans::graph::Backend::selected() == Some(xrg_plans::graph::Backend::Mlir) {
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
        #[cfg(not(all(xrg_experiment, xrg_live)))]
        let module = shader(main);
        let trace = d.cached_compute_pipeline(&w::ComputePipelineDescriptor {
            label: Some("XRack ray lighting"),
            module: &module,
            layout: None,
            entry_point: Some("trace"),
            compilation_options: Default::default(),
            cache: None,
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
                compilation_options: Default::default(),
                targets: &[Some(w::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(w::BlendState {
                        color: w::BlendComponent {
                            operation: w::BlendOperation::Add,
                            src_factor: w::BlendFactor::One,
                            dst_factor: w::BlendFactor::One,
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
            trace,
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
    range: f32,
    flags: u32,
    debug: u32,
    log: bool,
    log_all: bool,
    verify_skin: bool,
    gpu_skin: bool,
    refit: bool,
    gbuffer: bool,
    adaptive: bool,
    temporal: bool,
}
fn settings() -> Settings {
    static CFG: OnceLock<Settings> = OnceLock::new();
    *CFG.get_or_init(|| {
        let number = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u32>().ok());
        let flags = std::env::var("XRACK_RT_EFFECTS").map_or(15, |s| {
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
        });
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
            stable_slots: std::env::var("XRACK_RT_SLOTS").as_deref() == Ok("1"),
            step: number("XRACK_RT_STRIDE").unwrap_or(2).clamp(1, 4),
            range: number("XRACK_RT_DISTANCE").unwrap_or(250).clamp(1, 100000) as f32,
            flags,
            debug,
            log: std::env::var_os("XRACK_RT_STATS").is_some(),
            log_all: std::env::var("XRACK_RT_STATS").as_deref() == Ok("all"),
            verify_skin: std::env::var("XRACK_RT_VERIFY_SKIN").as_deref() == Ok("1"),
            gpu_skin: std::env::var("XRACK_RT_GPU_SKIN").as_deref() != Ok("0"),
            refit: std::env::var("XRACK_RT_REFIT").as_deref() != Ok("0"),
            gbuffer: std::env::var("XRACK_RT_GBUFFER").as_deref() != Ok("0"),
            adaptive: std::env::var("XRACK_RT_ADAPTIVE").as_deref() != Ok("0"),
            temporal: std::env::var("XRACK_RT_TEMPORAL").as_deref() != Ok("0"),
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
    cfg.gbuffer && cfg.debug != 5 && cfg.flags & 32 == 0 && cfg.flags != 0
}
impl View {
    /// Logical owned queue/history bytes, excluding driver acceleration structures.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn working_bytes(&self) -> (u64, u64) {
        let Some(h) = &self.history else {
            return (0, 0);
        };
        let queues = h.queues.as_ref().map_or(0, wave::Queues::bytes);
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
        (queues, textures + buffers)
    }
    pub fn begin_frame(&mut self) {
        self.recorded = false;
    }
    pub fn record(
        &mut self,
        d: &w::Device,
        e: &mut w::CommandEncoder,
        input: Inputs<'_>,
        stats: &mut SceneDrawStats,
    ) {
        let Inputs {
            surface,
            queue,
            color,
            depth,
            camera,
            objects,
            lights,
            path,
            motion,
        } = input;
        let Some(inv) = camera.inverse_clip_rows() else {
            return;
        };
        let cfg = settings();
        if color.texture().format() != HDR_FORMAT
            || d.limits().max_storage_buffers_per_shader_stage < 5
            || d.limits().max_storage_textures_per_shader_stage < 3
            || !d.features().contains(w::Features::EXPERIMENTAL_RAY_QUERY)
                && backend() == Backend::Query
            || cfg.flags == 0
        {
            return;
        }
        let size = [color.texture().width(), color.texture().height()];
        let extent = size.map(|n| n.div_ceil(cfg.step));
        let multi = depth.texture().sample_count() > 1;
        // Separate viewport encodes may be submitted together. Never mutate
        // an acceleration structure still referenced by an unsubmitted view.
        if self.recorded || self.history.as_ref().is_some_and(|h| h.path != path) {
            self.scene = Default::default();
            self.history = None;
        }
        self.recorded = true;
        if !self.scene.sync(d, queue, objects, camera, cfg.range) {
            self.history = None;
            return;
        }
        let Some(gpu) = &self.scene.gpu else {
            return;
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
        let pipeline = self.pipelines[usize::from(multi)]
            .get_or_insert_with(|| Programs::new(d, multi, query));
        let clip = camera.clip_rows();
        if self
            .history
            .as_ref()
            .is_none_or(|h| h.path != path || h.size != size || h.extent != extent)
        {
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
                path: path.to_vec(),
                frame: 0,
                lights: vec![],
                radiance: std::array::from_fn(|_| {
                    d.create_buffer(&w::BufferDescriptor {
                        label: Some("Ray world radiance history"),
                        size: 4 * 262144,
                        usage: w::BufferUsages::STORAGE | w::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                }),
                queues: pipeline
                    .wave
                    .as_ref()
                    .and_then(|_| wave::Queues::new(d, extent)),
                indirect: pipeline.indirect.as_ref().and_then(|_| {
                    let bytes = u64::from(extent[0]) * u64::from(extent[1]) * 32;
                    let limits = d.limits();
                    (bytes
                        <= limits
                            .max_buffer_size
                            .min(limits.max_storage_buffer_binding_size)
                            .min(96 << 20))
                    .then(|| {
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
                        if cfg.flags & 16 != 0 || cfg.debug == 6 {
                            extent
                        } else {
                            [1, 1]
                        },
                    )
                }),
            });
        }
        let Some(h) = self.history.as_mut() else {
            return;
        };
        if cfg.flags & 32 != 0 && (h.clip != clip || self.scene.changed || h.lights != lights) {
            h.lights = lights.to_vec();
            h.frame = 0;
        }
        let curr = (h.frame & 1) as usize;
        if cfg.log && (cfg.log_all || h.frame < 2 || h.frame.is_multiple_of(30)) {
            eprintln!(
                "XRack RT backend={} frame={} pixels={}x{} meshes={} triangles={} instances={} rebuilt={} skin={} refits={} top_refit={} slots={} skipped={} lights={} motion={} gbuffer={} adaptive={} wave={} lod_bias={} restir_gi={}",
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
                cfg.adaptive,
                h.queues.is_some(),
                cfg.lod_bias,
                h.indirect.is_some()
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
        let sun = lights
            .iter()
            .filter(|l| l.layers & camera.layer_mask() != 0)
            .find_map(|l| match l.source {
                SceneLightSource::Directional { toward_light } if l.casts_shadow => {
                    Some(toward_light)
                }
                _ => None,
            });
        floats(&mut u, sun.unwrap_or([0., 1., 0.]));
        floats(&mut u, [f32::from(u8::from(sun.is_some()))]);
        let mut points = [[0.; 4]; 64];
        let mut n = 0;
        for l in lights
            .iter()
            .filter(|l| l.layers & camera.layer_mask() != 0)
        {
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
            [
                gpu.roots as f32,
                cfg.flags as f32,
                cfg.debug as f32,
                n as f32,
            ],
        );
        floats(
            &mut u,
            [
                cfg.range,
                f32::from(u8::from(camera.reverse_depth())),
                f32::from(u8::from(motion.is_some())),
                (u32::from(surface.is_some())
                    | u32::from(cfg.adaptive) << 1
                    | u32::from(cfg.temporal) << 2
                    | u32::from(h.indirect.is_some()) << 3) as f32,
            ],
        );
        floats(&mut u, points.into_iter().flatten());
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
            buf(11, &h.radiance[1 - curr]),
            buf(12, &h.radiance[curr]),
            tex(13, surface.unwrap_or(color)),
            tex(14, &h.guide[1 - curr]),
            tex(15, &h.guide[curr]),
        ];
        if let (Some([age, trace]), Some(gi)) = (&pipeline.indirect, &h.indirect) {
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
            if cfg.log_all {
                q.read_counts(d, e, h.frame);
            }
        } else {
            let group = d.create_bind_group(&w::BindGroupDescriptor {
                label: Some("Ray tracing"),
                layout: &pipeline.trace.get_bind_group_layout(0),
                entries: &inputs,
            });
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                e,
                &w::ComputePassDescriptor {
                    label: Some("Ray scene queries"),
                    ..Default::default()
                },
            );
            pass.set_pipeline(&pipeline.trace);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(extent[0].div_ceil(8), extent[1].div_ceil(8), 1);
        }
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Ray filter"),
            layout: &pipeline.filter.get_bind_group_layout(0),
            entries: &[
                buf(0, &params),
                tex(1, &h.signal[curr]),
                tex(2, depth),
                tex(3, &h.guide[curr]),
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
        h.frame = h.frame.wrapping_add(1);
        h.clip = clip;
    }
}
