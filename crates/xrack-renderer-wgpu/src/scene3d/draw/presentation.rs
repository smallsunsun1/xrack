//! Plan the raster size and the display transform before allocating targets.
use super::setup::Source;
use super::*;
use std::{borrow::Cow, cell::RefCell};
use xrack_runtime::scene3d::{FogVolume3D, ReflectionProbe};

pub(super) struct Contents {
    pub has_drawables: bool,
    pub has_geometry: bool,
    pub has_particles: bool,
    pub display_sprites: bool,
    pub has_objects: bool,
    pub has_model_particles: bool,
    pub composite: bool,
}

pub(super) struct Surroundings<'a> {
    pub rgb: [f64; 3],
    pub alpha: f64,
    pub clear: wgpu::Color,
    pub environment: Option<EnvironmentInput<'a>>,
    pub has_material_probes: bool,
    pub ordered_skybox: bool,
    pub sky: Option<SkyboxInput<'a>>,
    pub fog_volumes: Vec<Cow<'a, FogVolume3D>>,
    pub probes: Option<Arc<[ReflectionProbe]>>,
    pub debug_probes: bool,
}

pub(super) struct Plan<'a> {
    pub size: [u32; 2],
    pub region: CaptureRegion,
    pub render_scene: bool,
    pub allow_msaa: bool,
    pub retain_display: bool,
    pub trace_rays: bool,
    pub ray_motion: Option<Rc<RefCell<motion::MotionHistory>>>,
    pub retain_depth: bool,
    pub post: PostSettings<'a>,
    pub reconstruction: Option<reconstruct::Plan>,
}

impl<'a> Surroundings<'a> {
    pub(super) fn new(
        source: &Source<'a>,
        geometry: Option<&SceneGeometry>,
        selection: Option<&'a SceneGeometry>,
        particles: Option<&ParticleDraw<'_>>,
    ) -> Self {
        let node = source.node;
        let camera = source.camera;
        let model = source.model;
        let offscreen = source.viewport.is_none();
        let reflection = source.reflection();
        let debug_material = source.diagnostic.active();
        let source_filter = source.source_filter;
        let scene_cubes = source.target.cubes;
        let color_pass = source.color_pass;
        let background = background(node);
        let [r, g, b] = linear_rgb(background);
        let alpha = if reflection {
            1.0
        } else {
            f64::from(background.0.to_be_bytes()[3]) / 255.0
        };
        let clear = wgpu::Color {
            r: r * alpha,
            g: g * alpha,
            b: b * alpha,
            a: alpha,
        };
        let environment = EnvironmentInput::from_node(node);
        let has_material_probes = geometry
            .as_ref()
            .is_some_and(|geometry| !geometry.material_probe_rows().is_empty())
            || particles.is_some_and(|draw| draw.model_meshes().any(Mesh3D::has_material_probe));
        let ordered_skybox = source_filter == CaptureRenderables::Skybox;
        let sky = (!debug_material)
            .then(|| {
                if ordered_skybox {
                    SkyboxInput::for_stage(node, environment.as_ref())
                } else {
                    SkyboxInput::from_node(node, environment.as_ref())
                }
            })
            .flatten();

        let fog_volumes = if debug_material || reflection || source.groups().fog == Some(false) {
            Vec::new()
        } else {
            volumetric_fog::prepare(node, camera.as_ref(), model.map(Arc::as_ref), selection)
        };

        let include_live_probes = color_pass.is_none() || !scene_cubes.is_empty();
        let view_probes = camera.filter(|_| !reflection).and_then(|camera| {
            viewport_reflections(
                node,
                model.map(Arc::as_ref),
                selection,
                camera.layer_mask(),
                include_live_probes,
            )
        });
        let probes = view_probes.as_ref();
        let debug_probes = !offscreen
            && camera.is_some_and(|camera| {
                probes.is_some_and(|probes| {
                    probes
                        .iter()
                        .any(|probe| probe_debug::visible(probe, camera.layer_mask()))
                })
            });
        Self {
            rgb: [r, g, b],
            alpha,
            clear,
            environment,
            has_material_probes,
            ordered_skybox,
            sky,
            fog_volumes,
            probes: view_probes,
            debug_probes,
        }
    }

    pub(super) fn plan(
        &self,
        source: &'a Source<'a>,
        ctx: &GpuPaintContext<'_>,
        reconstruction: &mut reconstruct::Reconstruction,
        contents: Contents,
    ) -> Plan<'a> {
        let camera = source.camera;
        let offscreen = source.viewport.is_none();
        let skybox = self.sky.is_some();
        let fog_background = !self.fog_volumes.is_empty();
        let region = source.area.region;
        let retain_display = source.viewport.is_some_and(|v| v.retain_display)
            && !self.debug_probes
            && !source.shadow_debug.active();
        let composite_alpha = self.alpha < 1.0 && (camera.is_none() || !skybox);
        let lit = camera.is_some()
            && (self.environment.is_some()
                || skybox
                || self.has_material_probes
                || self.probes.is_some() && contents.has_geometry);
        let mut post = if source.diagnostic.active() {
            PostSettings::unprocessed(composite_alpha)
        } else {
            PostSettings::from_node(
                source.node,
                lit,
                contents.has_geometry || contents.has_model_particles,
                composite_alpha,
            )
        };
        if !offscreen && !source.diagnostic.active() {
            post.select_features(&source.extensions().features);
        }
        if !offscreen && matches!(ctx.format, HDR_FORMAT | wgpu::TextureFormat::Rgba32Float) {
            post.require_linear_intermediate();
        }
        if source.depth.disabled {
            post.focus = None;
        }
        let ray_view = !offscreen
            && !source.diagnostic.active()
            && !source.depth.disabled
            && source.inline_origin().is_none()
            && !source.load_color()
            && (contents.has_objects || source.ground_grid.is_some())
            && ray::enabled(source.node, ctx.device);
        let trace_rays = ray_view && contents.has_objects;
        let retain_depth = trace_rays
            || source.depth.shared.is_some()
            || !source.target.panels.is_empty()
            || source.extensions().needs_depth(offscreen)
            || !offscreen
                && (self.debug_probes || post.focus.is_some() || post.needs_effect_depth());
        let size = if (contents.has_drawables || skybox || fog_background)
            && (offscreen || !region.is_empty())
        {
            source.area.requested
        } else {
            ctx.size
        };
        // Depth of field maps output pixels to the raster depth texture.
        // Authored effects that read depth or normals still require a native grid.
        let direct_display = post.reconstructible(source.area.display);
        let linear_output = (!direct_display || contents.display_sprites)
            && reconstruction.allows_postprocessing()
            && source.area.display == CaptureRegion::Full
            && !composite_alpha
            && post.hdr
            && !post.needs_effect_depth()
            && !post.needs_effect_surface();
        let reconstruction = if reconstruction.enabled_for(source.groups().reconstruction)
            && (direct_display || linear_output)
            && !retain_display
            && size == ctx.size
            && ctx.format == COLOR_FORMAT
            && self.can_reconstruct(source, &contents)
            && (!contents.has_particles
                || (contents.display_sprites && trace_rays && linear_output))
        {
            source.owner().zip(camera).and_then(|(owner, camera)| {
                reconstruction.plan(
                    owner,
                    camera,
                    ctx.size,
                    source.area.display,
                    linear_output,
                    source.groups(),
                )
            })
        } else {
            None
        };
        // Keep grid blending in the same linear target while a loader
        // mounts or removes the first mesh. An empty grid view needs no
        // ray dispatch. Decide reconstruction eligibility before this step.
        if ray_view {
            post.require_linear_intermediate();
        }
        let retain_depth = retain_depth || reconstruction.as_ref().is_some_and(|p| p.vendor);
        let (size, region) = reconstruction.as_ref().map_or((size, region), |plan| {
            (
                plan.size,
                CaptureRegion::scissor(source.viewport.and_then(|v| v.scissor), plan.size),
            )
        });
        let render_scene = (offscreen || !region.is_empty())
            && (self.debug_probes
                || contents.has_drawables
                || !source.target.panels.is_empty()
                || self.environment.is_some()
                || skybox
                || fog_background);
        Plan {
            size,
            region,
            retain_display,
            trace_rays,
            ray_motion: None,
            retain_depth,
            post,
            reconstruction,
            render_scene,
            allow_msaa: contents.has_drawables || fog_background,
        }
    }

    // Captures, retained textures and authored AA already own their history.
    fn can_reconstruct(&self, source: &Source<'_>, contents: &Contents) -> bool {
        source.viewport.is_some()
            && !source.load_color()
            && !source.diagnostic.active()
            && !self.debug_probes
            && !source.shadow_debug.active()
            && source.inline_origin().is_none()
            && source.target.panels.is_empty()
            && !contents.composite
            && self.sky.is_none()
            && self.fog_volumes.is_empty()
            && source.extensions().is_empty()
            && source.sample().is_none()
            && contents.has_drawables
            && !source.area.region.is_empty()
            && !source.node.boolean("cache-rendering", false)
    }
}

pub(super) fn motion_history<'a>(
    sample: Option<&'a AaSample>,
    reconstruction: Option<&'a reconstruct::Plan>,
) -> Option<&'a Rc<RefCell<motion::MotionHistory>>> {
    match sample {
        Some(AaSample::Temporal(sample)) => sample.motion.as_ref(),
        _ => reconstruction.and_then(|plan| plan.motion.as_ref()),
    }
}

impl Plan<'_> {
    pub(super) fn publish(
        &self,
        stats: &mut SceneDrawStats,
        size: [u32; 2],
        geometry: Option<&SceneGeometry>,
        node: &Node,
    ) {
        stats.last_texture_size = size;
        stats.last_raster_size = self.size;
        if geometry.is_some_and(|g| g.raster_size() > 0.)
            && let Some(handle) = node.geometry_handle()
        {
            handle.publish_scene_raster(self.size);
        }
        stats.last_sample_count = 1;
        stats.raster_pixels = stats
            .raster_pixels
            .saturating_add(u64::from(self.size[0]) * u64::from(self.size[1]));
    }

    /// Empty views can still clear attachments and resolve background effects.
    pub(super) fn clear(
        self,
        renderer: &mut SceneRenderer,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        source: &Source<'_>,
        clear: wgpu::Color,
    ) -> Option<Rc<DisplayFrame>> {
        if source.inline_origin().is_some() || source.load_shared() {
            return None;
        }
        let depth = &source.depth;
        if depth.discard && depth.supplied.is_some() {
            record_capture_depth_discard(&mut renderer.stats, depth.stencil);
        }
        if let Some(named) = source.named_geometry() {
            drop(
                named.begin(
                    ctx.encoder,
                    depth.supplied,
                    (
                        depth.clear,
                        depth.shared,
                        source.history,
                        !source.target.panels.is_empty(),
                        depth.discard,
                    ),
                    depth.stencil,
                    named
                        .combined
                        .then_some((ctx.target, clear, source.multisample)),
                ),
            );
            return None;
        }
        let sample = source.sample();
        if let Some(history) = motion_history(sample, self.reconstruction.as_ref()) {
            *history.borrow_mut() = Default::default();
        }
        let supersampled = self.size != ctx.size;
        let post_target = (source.viewport.is_some()
            && (supersampled || self.post.needs_target() || sample.is_some()))
        .then(|| {
            renderer.postprocess.target(
                ctx.device,
                self.size,
                self.post.uses_linear_intermediate(),
                supersampled,
            )
        });
        let target = post_target.as_ref().unwrap_or(ctx.target);
        let stencil = depth
            .stencil
            .and_then(|s| s.operations_with_store(true, capture_store(depth.discard)));
        viewport_pass(
            ctx.encoder,
            source.multisample.map_or(target, |c| c.color),
            source.multisample.map(|_| target),
            depth.supplied,
            depth.shared.is_some() && !depth.discard,
            (
                (!source.load_color()).then_some(clear),
                depth.initial,
                stencil,
            ),
            source.keep_samples(),
        );
        if let Some(intermediate) = &post_target {
            return renderer.resolve_postprocessing(
                ctx,
                queue,
                (intermediate, Some(self.size)),
                (None, None, Some(source.target.captures), None),
                (self.post, sample, None, source.owner(), self.retain_display),
            );
        }
        self.retain_display
            .then(|| renderer.postprocess.pin_direct(ctx.target))
    }
}

impl Plan<'_> {
    pub(super) fn post_target(
        &self,
        source: &Source<'_>,
        ctx: &GpuPaintContext<'_>,
        reconstruction: &mut reconstruct::Reconstruction,
        postprocess: &mut PostProcess,
    ) -> Option<wgpu::TextureView> {
        let supersampled = self.size != ctx.size;
        if source.viewport.is_none()
            || !(supersampled || self.post.needs_target() || source.sample().is_some())
        {
            return None;
        }
        Some(if let Some(plan) = &self.reconstruction {
            reconstruction.target(ctx.device, plan)
        } else {
            postprocess.target(
                ctx.device,
                self.size,
                self.post.uses_linear_intermediate(),
                supersampled,
            )
        })
    }
}
