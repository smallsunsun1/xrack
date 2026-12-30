//! Record one 3D view. Resources live on the recording stack, while each
//! stage borrows just the scene data and caches it needs.
use super::*;
use extensions::PreparedExtensions;
use screen_lighting::OpaqueSurfaces;
use transparency::TransparencyFrame;

mod attachments;
mod auxiliary;
mod bindings;
mod blending;
mod capture;
mod color;
mod depth;
mod display;
mod forward;
mod lighting;
mod opaque;
mod prepare;
mod presentation;
mod setup;
mod sprites;
mod surfaces;
mod triangles;
mod uniforms;
mod visibility;

/// The authored, jittered and clipped projections have different uses.
/// Never cull with the clipped raster camera.
struct View<'a> {
    camera: &'a SceneCamera,
    culling_camera: &'a SceneCamera,
    raster_camera: &'a SceneCamera,
    raster: RasterMode,
    raster_size: [u32; 2],
    display_region: CaptureRegion,
    region: CaptureRegion,
    clip_offset: [f32; 2],
    inline_origin: Option<[u32; 2]>,
    offscreen: bool,
    depthless: bool,
    reverse_depth: bool,
    renderables: CaptureRenderables,
    pipeline: CapturePipelineState,
    stencil: Option<&'a StencilPass>,
    blend_constant: Option<wgpu::Color>,
    panels: &'a [&'a spatial_capture::Panel],
}

impl View<'_> {
    fn prepare(&self, pass: &mut RecordedRenderPass<'_>) {
        if let Some(stencil) = self.stencil {
            stencil.set_reference(pass);
        }
        if let Some(constant) = self.blend_constant {
            pass.set_blend_constant(constant);
        }
        self.region.clip(pass);
    }

    fn stencil_ops(&self, first: bool, discard: bool) -> Option<wgpu::Operations<u32>> {
        self.stencil
            .and_then(|pass| pass.operations_with_store(first, capture_store(discard)))
    }
}

/// Fields borrowed independently of the command encoder and the cached
/// attachments. A draw can update the caches without borrowing SceneGpu.
struct MeshEncoder<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    meshes: &'a mut MeshCache,
    pipelines: &'a mut Pipelines,
    stats: &'a mut SceneDrawStats,
}

/// Immutable binding inputs shared between the opaque and blended passes.
struct Sprites<'a> {
    batches: &'a ParticleBatches,
    output: ColorOutput<'a>,
    view: Option<&'a wgpu::Buffer>,
    linked: Option<&'a linked_transparency::LinkedFrame<'a>>,
    depth: &'a wgpu::TextureView,
    soft_depth: Option<&'a ParticleDepth>,
    has_particles: bool,
    section: bool,
}

struct ColorPasses<'a> {
    view: &'a View<'a>,
    output: ColorOutput<'a>,
    draws: Option<&'a MeshColorDraws<'a>>,
    globals: &'a wgpu::BindGroup,
    environment: &'a wgpu::BindGroup,
    reflections: ColorEnvironments<'a>,
    global_reflections: ColorEnvironments<'a>,
    lightmaps: Option<&'a LightmapBindings<'a>>,
    extensions: Option<&'a PreparedExtensions<'a>>,
    sprites: Sprites<'a>,
    zero_data: &'a wgpu::Buffer,
    targets: ColorTargets<'a>,
    blend: Blending,
}

#[derive(Clone, Copy)]
struct Blending {
    has_custom_blend: bool,
    ordered_material: bool,
    visible_transparency: bool,
    world_alpha: bool,
    weighted: bool,
    weighted_meshes: bool,
    sorted_meshes: bool,
    direct_models: bool,
}

struct ColorTargets<'a> {
    color: &'a wgpu::TextureView,
    opaque: &'a wgpu::TextureView,
    depth: &'a wgpu::TextureView,
    multisampled: Option<&'a wgpu::TextureView>,
    snapshot: Option<&'a wgpu::Buffer>,
    discard: Option<CaptureDepthPass>,
    keep_samples: bool,
    retain_depth: bool,
    capturing: bool,
    defer_sprites: bool,
    continue_opaque: bool,
    blend_after_panels: bool,
}

/// All cameras and source geometry are borrowed from the draw stack. The
/// recorder consumes the extension frame once, after the last color pass.
struct Frame<'a> {
    table_draw: Option<&'a instances::TableDraw>,
    source: &'a setup::Source<'a>,
    view: View<'a>,
    path: &'a [usize],
    geometry: Option<&'a Arc<SceneGeometry>>,
    selection: Option<&'a SceneGeometry>,
    particle_draw: Option<&'a ParticleDraw<'a>>,
    particle_sampling: Option<std::time::Duration>,
    composite: Option<CompositeInput<'a>>,

    eligibility: visibility::Eligibility,
    extensions: Option<PreparedExtensions<'a>>,
    surroundings: presentation::Surroundings<'a>,
    plan: presentation::Plan<'a>,
}

/// Inputs shared by the auxiliary and forward passes. A single view owns
/// the extension callbacks. Forward submission consumes them exactly once.
struct Passes<'a, 'f> {
    frame: &'a mut Frame<'f>,
    queue: &'a wgpu::Queue,
    rows: visibility::Batches<'a>,
    output: ColorOutput<'f>,
    surface: &'a surfaces::SurfacePlan,
    known_inputs: bool,
    lod_fade: bool,
    keep_casters: bool,
    storage_geometry: bool,
    triangle_path: world::TrianglePath,
    light_class: u32,
}

impl Passes<'_, '_> {
    fn needs_volume_depth(&self) -> bool {
        self.surface.transmission.is_some_and(|t| t.needs_depth)
    }
    fn triangle_pass<'a>(
        &'a self,
        native: &'a mut render_world::triangles::Native,
        calibration: Option<&'a mut render_world::calibration::Calibration>,
    ) -> triangles::TrianglePass<'a> {
        let view = &self.frame.view;
        triangles::TrianglePass {
            view,
            eligible: view.supports_triangles(self.output)
                && self.storage_geometry
                && self.known_inputs
                && self.surface.transmission.is_none()
                // Single-sample screen lighting consumes the same opaque
                // indices. Keep the multisample snapshot path independent.
                && (!self.surface.effects.active() || self.output.samples() == 1),
            scene_depth: self.surface.depth.hiz && self.surface.depth.scene,
            path: self.triangle_path,
            calibration: calibration.filter(|_| self.triangle_path == world::TrianglePath::Auto),
            light_class: self.light_class,
            samples: self.output.samples(),
            native,
        }
    }
}

impl SceneRenderer {
    // Only an unfiltered, ordinary opaque pass may consume a template
    // geometry. All CPU consumers continue to query the current SceneModel.
    fn resident_tables(
        &mut self,
        source: &setup::Source<'_>,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
    ) -> Option<instances::TableDraw> {
        let viewport = source.viewport?;
        let camera = source.camera.as_ref()?;
        let node = source.node;
        let model = source.model?;
        if !self.indirect_instances
            || self.reference_batches
            || ray::enabled(node, ctx.device)
            || !instances::batch_materials()
            || !camera.frustum_culling(node)
            || !camera.sections().is_empty()
            || viewport.inline.is_some()
            || viewport.sample.is_some()
            || !source.extensions().is_empty()
            || source.depth.disabled
            || source.depth.stencil.is_some()
            || source.pipeline != CapturePipelineState::default()
            || source.area.region != CaptureRegion::Full
            || source.diagnostic.active()
            || source.shadow_debug.active()
            || viewport_models(node).is_some()
            || model.has_spatial_reflections()
            || !source.target.cubes.is_empty()
            || !source.target.panels.is_empty()
            || node.properties.contains_key("reflection-probes")
            || retained_view::Sampling::from_node(node).is_active()
            || particles::needs_live_geometry(node)
            || [
                "screen-space-reflections",
                "screen-space-global-illumination",
                "collision-debug",
                "debug-wireframe",
            ]
            .iter()
            .any(|name| node.boolean(name, false))
        {
            return None;
        }
        let scene = self.scene.as_mut()?;
        let layout = model.table_projection()?;
        if !model.uses_primary_tables(
            camera,
            xrack_runtime::scene3d::SceneLodFade::from_node(node),
        ) {
            return None;
        }
        scene.shadows.gpu_fitting = self.gpu_shadow_fitting;
        let before = scene.instances.uploaded_bytes();
        let draw = scene.instances.resident_draw(
            (ctx.device, queue, ctx.encoder, &mut scene.uploads),
            (
                layout,
                &source.selection(),
                self.instance_budget.unwrap_or(32 * 1024 * 1024),
            ),
            &mut scene.meshes,
            (camera, source.area.requested),
            (
                node.boolean("shadows", false),
                node.boolean("depth-prepass", false) || node.boolean("ambient-occlusion", false),
            ),
            &mut self.stats,
        )?;
        xrack_runtime::update_profile::upload(
            "instance-upload",
            node.element_id().unwrap_or("<unnamed>"),
            scene.instances.uploaded_bytes().saturating_sub(before) as usize,
        );
        Some(draw)
    }

    pub(super) fn draw_target(
        &mut self,
        node: &Node,
        mut ctx: GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        path: &[usize],
        camera: Option<SceneCamera>,
        target: DrawTarget<'_>,
    ) -> Option<Rc<DisplayFrame>> {
        let all_models = CaptureModels::default();
        let viewport_extensions = if target.viewport().is_some_and(|v| v.inline.is_none()) {
            extensions::ViewExtensions::for_names(node.strings("render-extensions"))
        } else {
            Default::default()
        };
        let projected = viewport_extensions.groups.project(node);
        let node = projected.as_ref().unwrap_or(node);
        let source = setup::Source::new(
            &target,
            node,
            viewport_extensions,
            camera,
            &mut ctx,
            &mut self.capture_color_reload,
            &all_models,
        );
        // A viewport can sample textures from the previous frame while the
        // renderer updates its binding caches. Captures carry their own inputs.
        let items = source.viewport.map(|_| Arc::clone(&self.item_textures));
        let composite = source.composite(items.as_deref());
        let extensions = source.extensions();
        let model = source.model;
        let capture_extensions = source.begin_capture(
            &mut ctx,
            queue,
            &mut self.transient_textures,
            &self.world_textures,
        );
        let capture_mesh_draws = capture_extensions
            .as_ref()
            .is_some_and(|e| e.has_mesh_draws());
        let table_draw = self.resident_tables(&source, &mut ctx, queue);
        let (geometry, lod_geometry) = match &table_draw {
            // The shadow pass fits the live table, retaining physical slot
            // numbers for the seed geometry's draw commands.
            Some(draw) => (Some(draw.templates.clone()), None),
            _ => source.geometry(capture_mesh_draws),
        };
        let selection = geometry.as_deref().or(lod_geometry.as_deref());

        let objects = geometry
            .as_ref()
            .map(|g| g.objects())
            .filter(|objects| !objects.is_empty());
        let object_count = objects.map_or(0, |objects| objects.len());
        let eligibility = target.visible_objects(
            node,
            model.map(Arc::as_ref),
            geometry.as_deref(),
            camera.as_ref(),
            &mut self.stats,
        );
        let has_geometry = eligibility
            .as_ref()
            .map_or(object_count, |mask| mask.visible_count())
            != 0;

        #[cfg(xrg_live)]
        let trace_stages = xrg_frame::Stages::start();

        let (particle_draw, particle_sampling) =
            source.sample_particles(selection, &mut self.viewport_collector);
        let captured_particles = source.captured_particles();
        let particles = captured_particles
            .map(|p| p.draw)
            .or(particle_draw.as_ref());
        let has_particles = particles.is_some();
        let has_drawables = has_geometry
            || has_particles
            || composite.is_some()
            || source.ground_grid.is_some()
            || !extensions.is_empty();
        self.stats.lod_objects = self
            .stats
            .lod_objects
            .saturating_add(geometry.as_ref().map_or(0, |g| g.lod_objects as u64));
        let surroundings =
            presentation::Surroundings::new(&source, geometry.as_deref(), selection, particles);
        let mut plan = surroundings.plan(
            &source,
            &ctx,
            &mut self.reconstruction,
            presentation::Contents {
                has_drawables,
                has_geometry,
                has_particles,
                display_sprites: captured_particles.is_none()
                    && particles.is_some_and(ParticleDraw::can_overlay)
                    && !source.node.boolean("order-independent-transparency", false)
                    && !matches!(
                        source.node.text("oit-method"),
                        Some("linked-list" | "weighted")
                    )
                    && source.depth.stencil.is_none()
                    && source.pipeline.blend.is_none()
                    && source.pipeline.color_write_mask == 15
                    && pipeline::uses_material_prepass(source.pipeline),
                has_objects: objects.is_some(),
                has_model_particles: particles.is_some_and(|p| p.model_meshes().next().is_some()),
                composite: composite.is_some(),
            },
        );

        let offscreen = source.viewport.is_none();

        if plan.trace_rays
            && ray::motion_requested()
            && presentation::motion_history(source.sample(), plan.reconstruction.as_ref()).is_none()
        {
            plan.ray_motion = Some(
                self.ray
                    .get_or_insert_with(Default::default)
                    .motion(path, source.owner()),
            );
        }
        if !offscreen {
            plan.publish(&mut self.stats, ctx.size, geometry.as_deref(), node);
        }
        let Some(camera) = camera.filter(|_| plan.render_scene) else {
            return plan.clear(self, &mut ctx, queue, &source, surroundings.clear);
        };
        let (clip_offset, culling_camera) = source.culling_camera(camera, &plan);
        let raster_camera = plan.region.camera(culling_camera);
        let view = View {
            camera: &camera,
            culling_camera: &culling_camera,
            raster_camera: &raster_camera,
            raster: RasterMode::select(ctx.device, source.pipeline.wireframe),
            raster_size: plan.size,
            display_region: source.area.display,
            region: plan.region,
            clip_offset,
            inline_origin: source.inline_origin(),
            offscreen,
            depthless: source.depth.disabled,
            reverse_depth: source.depth.reversed,
            renderables: source.renderables(),
            pipeline: source.pipeline,
            stencil: source.depth.stencil,
            blend_constant: source.blend_constant,
            panels: target.panels,
        };
        let mut extensions = source.begin_view(
            &view,
            capture_extensions,
            &mut ctx,
            queue,
            &mut self.transient_textures,
            &self.world_textures,
        );
        let eligibility = visibility::Eligibility::resolve(
            &source,
            geometry.as_deref(),
            extensions.as_mut(),
            eligibility,
            object_count,
        );
        self.record_view(
            ctx,
            queue,
            Frame {
                table_draw: table_draw.as_ref(),
                source: &source,
                view,
                path,
                geometry: geometry.as_ref(),
                selection,
                particle_draw: particle_draw.as_ref(),
                particle_sampling,
                composite,
                eligibility,
                extensions,
                surroundings,
                plan,
            },
            #[cfg(xrg_live)]
            trace_stages,
        )
    }

    fn record_view(
        &mut self,
        mut ctx: GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        mut frame: Frame<'_>,
        #[cfg(xrg_live)] mut trace_stages: xrg_frame::Stages,
    ) -> Option<Rc<DisplayFrame>> {
        #[cfg(xrg_live)]
        trace_stages.mark("visibility");
        let display = if frame.view.raster_size == ctx.size
            && frame.source.sample().is_none()
            && frame.plan.reconstruction.is_none()
        {
            frame
                .plan
                .post
                .display_graph(ctx.format, frame.plan.retain_display)
        } else {
            None
        };
        self.screen_lighting.begin_view(display);
        let scene = self.scene.get_or_insert_with(|| {
            SceneGpu::new(
                ctx.device,
                queue,
                &self.item_textures,
                (
                    self.postprocess.effects.images.clone(),
                    self.postprocess.effects.projections.clone(),
                    self.native_anisotropy,
                ),
                (self.compute_instances, self.storage_geometry),
            )
        });

        scene.instances.reference = self.reference_batches;
        scene.deformations.gpu_palettes = self.compute_instances && !self.cpu_palettes;
        let defaults = CaptureShaderConstants::default();
        let shader_constants = frame
            .source
            .color_pass
            .map_or(&defaults, |capture| capture.shader_constants);
        // A reconstructed HDR view composites direct sprites *after* the
        // temporal resolve. Keep them out of the opaque ray replacement and
        // its history. Every other view uses the existing particle passes.
        let display_particles = if frame.plan.reconstruction.is_some() {
            frame
                .particle_draw
                .take()
                .map(|draw| sprites::ParticleSample {
                    draw: Some(draw),
                    selection: frame.selection,
                    elapsed: frame.particle_sampling,
                    camera: *frame.view.camera,
                    weighted: false,
                    shadows: false,
                    weight_scale: 0.,
                })
        } else {
            None
        };
        // Use one geometry policy for Hi-Z eligibility and the later index producer.
        let triangle_path = frame
            .source
            .groups()
            .geometry_path()
            .unwrap_or(self.triangle_path);
        // Resolve extensions before selecting the native stream and its render targets.
        let ready = frame.prepare(
            &mut ctx,
            queue,
            scene,
            prepare::Inputs {
                stats: &mut self.stats,
                items: &self.item_textures,
                shader_constants,
                indirect: self.indirect_instances,
                #[cfg(target_os = "macos")]
                initial_indices_prepared: &mut self.initial_indices_prepared,
                support: surfaces::Support {
                    samples: &self.sample_support,
                    linked: self.linked_transparency_supported,
                    per_sample: self.per_sample_shading,
                    storage: self.storage_geometry,
                    triangle_path,
                },

                opaque: &mut self.opaque_depth,
            },
        );
        let prepare::Prepared {
            masks,
            instances,
            gpu_plan,
            augment_textures,
            illumination,
            output,
            surface,
        } = ready;
        // The surface plan is frozen before allocation. All downstream
        // decisions share the same sample count, depth policy and visibility.
        let effects = surface.effects;
        let raster_size = frame.view.raster_size;
        let sample_count = surface.samples.count;
        let view = &frame.view;
        let weighted = surface.blend.weighted;
        let camera = *view.camera;
        let raster_camera = *view.raster_camera;
        let keep_casters = frame.source.node.boolean("shadows", false);
        let captured_particles = frame.source.captured_particles();
        let surfaces = effects.active().then(|| {
            self.screen_lighting.surfaces(
                ctx.device,
                raster_size,
                sample_count,
                super::screen_lighting::IndirectLayout::select(
                    effects,
                    self.sample_support.compact_diffuse(sample_count),
                ),
            )
        });
        let post_target = frame.plan.post_target(
            frame.source,
            &ctx,
            &mut self.reconstruction,
            &mut self.postprocess,
        );
        let target = post_target.as_ref().unwrap_or(ctx.target);
        let pool = attachments::Pool {
            scratch: &mut self.transient_textures,
            inline_depth: &mut self.inline_depth,
            depth: &mut self.depth,
            sampled_depth: &mut self.sampled_depth,
            continued_color: &mut self.continued_color,
            multisampled_color: &mut self.multisampled_color,
        };

        let targets = pool.acquire(
            &mut ctx,
            &frame,
            &surface,
            output,
            attachments::Buffers {
                screen: surfaces,
                transmission: &mut self.transmission,
                transparency: &mut self.transparency,
                pipelines: &mut scene.pipelines,
                stats: &mut self.stats,
            },
            target,
        );
        let rows = visibility::Batches::prepare(
            visibility::Rows {
                masks: &masks,
                instances: instances.as_ref(),
                shader_constants,
            },
            &frame,
            &mut ctx,
            queue,
            scene,
            &mut self.stats,
            visibility::BatchPlan {
                surface: &surface,
                gpu_plan,
                lights: &illumination.lights,
                #[cfg(xrg_live)]
                trace: &mut trace_stages,
            },
        );
        let weight_scale = if weighted {
            transparency_weight_scale(&camera)
        } else {
            0.0
        };
        let viewport_particles;
        let (particles, particle_view) = if let Some(captured) = captured_particles {
            self.stats.particle_view_uploads = self.particles.view_uploads();
            (captured.batches, captured.view)
        } else {
            viewport_particles = sprites::ParticleSample {
                draw: frame.particle_draw,
                selection: frame.selection,
                elapsed: frame.particle_sampling,
                shadows: keep_casters,
                camera: raster_camera,
                weighted,
                weight_scale,
            }
            .prepare(
                &mut ctx,
                queue,
                &mut self.particles,
                &mut self.stats,
                &mut self.viewport_collector,
            );
            (&viewport_particles.0, viewport_particles.1.as_ref())
        };

        let passes = Passes {
            queue,
            rows,
            output,
            surface: &surface,
            known_inputs: frame.extensions.as_ref().is_none_or(|e| e.managed_world()),
            lod_fade: frame.geometry.is_some_and(|g| g.lod_fade),
            keep_casters,
            storage_geometry: self.storage_geometry,
            triangle_path,
            light_class: illumination.lights.lights().len().next_power_of_two() as u32,
            frame: &mut frame,
        };
        let shading = passes.lighting(
            &mut ctx,
            scene,
            &mut self.stats,
            self.triangle_calibration.as_mut(),
            lighting::LightingInputs {
                illumination,
                augment_textures,
                weight_scale,
                particles,
                shadow_cameras: &mut self.shadow_cameras,
                targets: &targets,
                screen_lighting: &mut self.screen_lighting,
                #[cfg(xrg_live)]
                controller: self.frame_controller.as_deref_mut(),
                #[cfg(xrg_live)]
                trace: &mut trace_stages,
            },
        );
        #[cfg(not(target_family = "wasm"))]
        let direct = if self.postprocess.window_target.is_some()
            && targets.screen.is_none()
            && targets.capture.is_none()
            && !weighted
            && passes.known_inputs
            && passes.frame.view.inline_origin.is_none()
        {
            self.screen_lighting
                .direct_prefix(
                    target,
                    targets.allocated.depth,
                    targets.allocated.multisampled,
                    passes.frame.source.load_color(),
                )
                .map(|prefix| (target.texture().clone(), prefix))
        } else {
            None
        };
        let fog_marker = (!passes.frame.surroundings.fog_volumes.is_empty())
            .then(|| crate::feature_profile::begin("volumetric-fog"))
            .flatten();
        let completed = passes.forward(
            &mut ctx,
            scene,
            &mut self.stats,
            shading,
            forward::ColorInputs {
                builds: self.bundle_builds.as_ref(),
                particles: &mut self.particles,
                batches: particles,
                particle_view,
                target,
                targets,
                calibration: self.triangle_calibration.as_mut(),
                composite_inputs: &mut self.composite_inputs,
                spatial_capture: &mut self.spatial_capture,
                postprocess: &mut self.postprocess,
                opaque_depth: &mut self.opaque_depth,
                screen_lighting: &mut self.screen_lighting,
                motion: &mut self.motion,
                grid: &mut self.grid,
                #[cfg(any(
                    target_os = "ios",
                    target_os = "windows",
                    all(test, not(target_arch = "wasm32"))
                ))]
                first_draw: self.first_draw.as_mut(),
                #[cfg(xrg_live)]
                trace: &mut trace_stages,
            },
        )?;
        if let Some(marker) = fog_marker {
            marker.finish("shared forward pass", None, 0);
        }
        let display = completed.present(
            self,
            &mut ctx,
            queue,
            frame,
            post_target,
            display_particles.map(|sample| sprites::Overlay { sample, output }),
            #[cfg(xrg_live)]
            &mut trace_stages,
        );
        #[cfg(not(target_family = "wasm"))]
        if let Some((source, prefix)) = direct {
            self.postprocess.link_forward(source, prefix);
        }
        self.screen_lighting.clear_finished();
        display
    }
}
