//! Motion and reconstruction use the render resolution. Overlays are recorded
//! afterwards against the original camera and the display-space scissor.
use super::*;
use xrack_runtime::{
    PhysicsDebugVertex,
    scene3d::{ReflectionProbe, SceneModel},
};

pub(super) struct Display<'a> {
    pub view: &'a View<'a>,
    pub source: Option<&'a wgpu::TextureView>,
    pub depth: Option<&'a FocusDepth>,
    pub surface: Option<&'a EffectSurface>,
    pub captures: Option<&'a CaptureViews>,
    pub motion: Option<&'a MotionInputs>,
    pub post: PostSettings<'a>,
    pub sample: Option<&'a AaSample>,
    pub owner: Option<effect_history::Owner<'a>>,
    pub retain_display: bool,
    pub clear: wgpu::Color,
}

pub(super) struct RayScene<'a> {
    pub material_inputs: ray::MaterialInputs,
    pub node: &'a Node,
    pub path: &'a [usize],
    pub model: Option<&'a SceneModel>,
    pub objects: &'a Arc<[SceneObject]>,
    pub models: &'a CaptureModels,
    pub source_filter: CaptureRenderables,
    pub lod_fade: bool,
    pub lighting: &'a ray::FrameLights,
    pub screen: ScreenSettings,
    pub ray_surface: bool,
}

impl View<'_> {
    pub(super) fn record_motion(
        &self,
        gpu: &mut MeshEncoder<'_>,
        ctx: &mut GpuPaintContext<'_>,
        motion: &mut MotionPass,
        history: &mut motion::MotionHistory,
        geometry: Option<(&MeshColorDraws<'_>, &Arc<[SceneObject]>)>,
        tracking: bool,
    ) -> Option<MotionInputs> {
        let Some((draws, objects)) = geometry.filter(|_| !self.display_region.is_empty()) else {
            *history = if tracking {
                motion::MotionHistory::tracking_depth()
            } else {
                Default::default()
            };
            return None;
        };
        if tracking
            && (self.depthless
                || objects.is_empty()
                || objects.len() as u64 * 80 > ctx.device.limits().max_storage_buffer_binding_size)
        {
            *history = motion::MotionHistory::tracking_depth();
            return None;
        }
        let mut motion_ctx = GpuPaintContext {
            size: if tracking { self.raster_size } else { ctx.size },
            encoder: &mut *ctx.encoder,
            ..*ctx
        };
        let (inputs, count) = motion.record(
            &mut motion_ctx,
            gpu.queue,
            (
                gpu.meshes,
                &gpu.pipelines.materials[0],
                &gpu.pipelines.deformations,
            ),
            (
                draws,
                objects,
                *self.raster_camera,
                self.raster,
                if tracking {
                    self.region
                } else {
                    self.display_region
                },
            ),
            history,
        );
        gpu.stats.motion_vector_draws += count;
        Some(inputs)
    }

    pub(super) fn debug_overlays(
        &self,
        renderer: &mut SceneRenderer,
        ctx: &mut GpuPaintContext<'_>,
        probes: Option<&[ReflectionProbe]>,
        depth: Option<&FocusDepth>,
        guides: Option<&Arc<[PhysicsDebugVertex]>>,
    ) {
        if !self.display_region.is_empty()
            && let (Some(probes), Some(depth)) = (probes, depth)
        {
            renderer.probe_debug.draw(
                ctx,
                probes,
                *self.camera,
                depth,
                self.clip_offset,
                self.display_region,
            );
            renderer.stats.reflection_debug_draws += 1;
        }
        if let Some(guides) = guides
            && let Some((lines, uploaded)) =
                renderer
                    .debug_lines
                    .draw(ctx, *self.camera, guides, self.display_region, false)
        {
            renderer.stats.shadow_debug_draws += 1;
            renderer.stats.shadow_debug_lines += u64::from(lines);
            renderer.stats.shadow_debug_uploads += u64::from(uploaded);
        }
    }
}

impl Display<'_> {
    pub(super) fn set_identity_region(
        &mut self,
        load_color: bool,
        supersampled: bool,
        effects: ScreenSettings,
        composited: bool,
    ) {
        // Only a one-to-one opaque view has a known constant value outside
        // the scissor. Postprocessing also checks the display transform.
        static SCISSOR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if matches!(self.view.display_region, CaptureRegion::Restricted { .. })
            && !self.view.offscreen
            && self.view.inline_origin.is_none()
            && !load_color
            && self.clear.a == 1.
            && !supersampled
            && self.sample.is_none()
            && !effects.active()
            && self.post.focus.is_none()
            && !self.post.has_effects()
            && !composited
            && *SCISSOR
                .get_or_init(|| std::env::var_os("XRACK_HDR_SCISSOR").is_none_or(|v| v != "0"))
        {
            self.post.identity_region = Some((self.view.display_region, self.clear));
        }
    }

    pub(super) fn trace(
        &self,
        renderer: &mut SceneRenderer,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        source: RayScene<'_>,
        rr: bool,
    ) -> Option<upscaler::RayGuides> {
        let (Some(color), Some(depth)) = (self.source, self.depth) else {
            return None;
        };
        let matrices = rr.then(|| self.view.camera.effect_matrix_rows()).flatten();
        let bias = ray::lod_bias();
        let camera = self.view.raster_camera;
        let ray_lod = source
            .model
            .filter(|_| bias != 1.0 || source.lod_fade)
            .map(|model| {
                model
                    .ray_geometry(camera, bias)
                    .for_capture(
                        model,
                        camera.layer_mask(),
                        source.source_filter,
                        None,
                        source.models,
                    )
                    .with_section_caps(camera, source.source_filter)
            });
        let objects = ray_lod.as_ref().map_or(source.objects, |g| g.objects());
        let ray_marker = crate::feature_profile::begin("ray-tracing");
        let result = renderer.ray.get_or_insert_with(Default::default).record(
            ctx.device,
            ctx.encoder,
            ray::Inputs {
                material_inputs: source.material_inputs,
                node: source.node,
                owner: self.owner,
                queue,
                capture: self.surface.filter(|_| source.ray_surface),
                rr: matrices.is_some() && self.motion.is_some(),
                color,
                depth: &depth.view,
                camera: *camera,
                clip_offset: if self.view.region == CaptureRegion::Full {
                    self.view.clip_offset
                } else {
                    [0.; 2]
                },
                objects,
                lighting: source.lighting,
                screen: source.screen,
                path: source.path,
                motion: self.motion.map(|m| &m.vectors),
            },
            &mut renderer.stats,
        );
        if let Some(m) = ray_marker {
            m.finish(
                if result.is_some() {
                    "ray guides"
                } else {
                    "no ray guides"
                },
                None,
                0,
            );
        }
        let traced = result?;
        let surface = self.surface?;
        let [view, projection, _] = matrices?;
        Some(upscaler::RayGuides {
            reset: traced.reset,
            light_motion: traced.light_motion,
            base: surface.material.as_ref()?[0].clone(),
            normals: surface.view.clone(),
            hits: traced.hits,
            view,
            projection,
        })
    }

    pub(super) fn resolve(
        self,
        renderer: &mut SceneRenderer,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        plan: Option<reconstruct::Plan>,
        guides: Option<upscaler::RayGuides>,
        overlay: Option<sprites::Overlay<'_>>,
    ) -> Option<Rc<DisplayFrame>> {
        if let Some(plan) = plan {
            if self.motion.is_some_and(|m| m.previous_vectors.is_some()) {
                renderer.stats.motion_reconstruction_frames += 1;
            }
            let linear = plan.linear_output.then(|| {
                renderer
                    .postprocess
                    .target(ctx.device, ctx.size, true, false)
            });
            let jitter = plan.offset;
            let reconstruction_marker = crate::feature_profile::begin("temporal-reconstruction");
            let (used, corrected) = renderer.reconstruction.resolve(
                &mut GpuPaintContext {
                    target: linear.as_ref().unwrap_or(ctx.target),
                    format: if linear.is_some() {
                        HDR_FORMAT
                    } else {
                        ctx.format
                    },
                    encoder: &mut *ctx.encoder,
                    ..*ctx
                },
                plan,
                self.clear,
                self.post.reconstruction_exposure(),
                self.motion,
                self.depth,
                guides.as_ref(),
            );
            if let Some(m) = reconstruction_marker {
                m.finish(
                    if renderer.reconstruction.used_dlss() {
                        "vendor"
                    } else {
                        "temporal"
                    },
                    None,
                    0,
                );
            }
            renderer.stats.dlss_rr_frames += u64::from(renderer.reconstruction.used_rr());
            renderer.stats.dlss_rr_highlight_frames += u64::from(corrected);
            renderer.stats.dlss_frames += u64::from(renderer.reconstruction.used_dlss());
            renderer.stats.reconstructed_frames += 1;
            renderer.stats.history_frames += u64::from(used);
            linear.and_then(|source| {
                if let (Some(overlay), Some(depth)) = (overlay, self.depth) {
                    overlay.record(renderer, ctx, queue, &source, depth, jitter);
                }
                renderer.resolve_postprocessing(
                    ctx,
                    queue,
                    (&source, None),
                    (
                        self.depth,
                        None,
                        self.captures,
                        Some(*self.view.raster_camera),
                    ),
                    (self.post, None, None, self.owner, false),
                )
            })
        } else if let Some(source) = self.source {
            renderer.resolve_postprocessing(
                ctx,
                queue,
                (source, Some(self.view.raster_size)),
                (
                    self.depth,
                    self.surface,
                    self.captures,
                    Some(*self.view.raster_camera),
                ),
                (
                    self.post,
                    self.sample,
                    self.motion,
                    self.owner,
                    self.retain_display,
                ),
            )
        } else {
            self.retain_display
                .then(|| renderer.postprocess.pin_direct(ctx.target))
        }
    }
}

/// Only these outputs outlive color recording. GPU leases for MSAA,
/// transmission, shadow uploads and mesh replay end before presentation.
pub(super) struct Completed {
    pub focus_depth: Option<FocusDepth>,
    pub effect_surface: Option<EffectSurface>,
    pub motion: Option<MotionInputs>,
    pub composited: bool,
    pub ray_surface: bool,
    pub ray_lights: Option<ray::FrameLights>,
    pub guides: Option<Arc<[PhysicsDebugVertex]>>,
    pub effects: ScreenSettings,
}
impl Completed {
    pub(super) fn present(
        self,
        renderer: &mut SceneRenderer,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        frame: Frame<'_>,
        post_target: Option<wgpu::TextureView>,
        overlay: Option<sprites::Overlay<'_>>,
        #[cfg(all(xrg_experiment, xrg_live))] trace_stages: &mut xrg_frame::Stages,
    ) -> Option<Rc<DisplayFrame>> {
        let Self {
            focus_depth,
            effect_surface,
            motion,
            composited,
            ray_surface,
            ray_lights,
            guides,
            effects,
        } = self;
        let objects = frame.objects();
        let view = &frame.view;
        let source = frame.source;
        let surroundings = &frame.surroundings;
        let probes = surroundings.probes.as_ref();
        let model = source.model;
        let load_color = source.load_color();
        let supersampled = view.raster_size != ctx.size;
        let lod_fade = frame.geometry.is_some_and(|g| g.lod_fade);
        let plan = frame.plan;
        let mut display = display::Display {
            view,
            source: post_target.as_ref(),
            depth: focus_depth.as_ref(),
            surface: effect_surface.as_ref(),
            captures: Some(source.target.captures),
            motion: motion.as_ref(),
            post: plan.post,
            sample: source.sample(),
            owner: source.owner(),
            retain_display: plan.retain_display,
            clear: surroundings.clear,
        };
        display.set_identity_region(load_color, supersampled, effects, composited);
        let rr = plan.reconstruction.as_ref().is_some_and(|p| p.vendor)
            && renderer.reconstruction.rr_available();
        let ray_guides = if let (Some(lighting), Some(objects)) = (ray_lights.as_ref(), objects) {
            let material_inputs = ray::MaterialInputs::new(
                renderer.viewport_item_versions(source.node, ctx.device),
                source.extensions(),
                source.color_pass.and_then(|p| p.extension).map_or_else(
                    || source.node.int("render-extension-revision").unwrap_or(0),
                    |extension| extension.revision,
                ),
                source.target.captures,
            );
            display.trace(
                renderer,
                ctx,
                queue,
                display::RayScene {
                    material_inputs,
                    node: source.node,
                    path: frame.path,
                    model: model.map(Arc::as_ref),
                    objects,
                    models: source.models,
                    source_filter: source.source_filter,
                    lod_fade,
                    lighting,
                    screen: effects,
                    ray_surface,
                },
                rr,
            )
        } else {
            None
        };
        let prepared = display.resolve(
            renderer,
            ctx,
            queue,
            plan.reconstruction,
            ray_guides,
            overlay,
        );
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("display");
        if (guides.is_some() || surroundings.debug_probes)
            && let Some(draw) = renderer.take_window_display()
        {
            draw.encode(ctx.encoder);
        }
        view.debug_overlays(
            renderer,
            ctx,
            surroundings
                .debug_probes
                .then_some(probes)
                .flatten()
                .map(Arc::as_ref),
            focus_depth.as_ref(),
            guides.as_ref(),
        );
        prepared
    }
}
