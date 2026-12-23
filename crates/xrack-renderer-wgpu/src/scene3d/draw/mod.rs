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

impl SceneRenderer {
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
        let source = setup::Source::new(
            &target,
            node,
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
        let (geometry, lod_geometry) = source.geometry(capture_mesh_draws);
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

        #[cfg(all(xrg_experiment, xrg_live))]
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
        let plan = surroundings.plan(
            &source,
            &ctx,
            &mut self.reconstruction,
            presentation::Contents {
                has_drawables,
                has_geometry,
                has_particles,
                has_objects: objects.is_some(),
                has_model_particles: particles.is_some_and(|p| p.model_meshes().next().is_some()),
                composite: composite.is_some(),
            },
        );

        let offscreen = source.viewport.is_none();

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
            #[cfg(all(xrg_experiment, xrg_live))]
            trace_stages,
        )
    }

    fn record_view(
        &mut self,
        mut ctx: GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        mut frame: Frame<'_>,
        #[cfg(all(xrg_experiment, xrg_live))] mut trace_stages: xrg_frame::Stages,
    ) -> Option<Rc<DisplayFrame>> {
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("visibility");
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

        let defaults = CaptureShaderConstants::default();
        let shader_constants = frame
            .source
            .color_pass
            .map_or(&defaults, |capture| capture.shader_constants);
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
                    triangle_path: self.triangle_path,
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
        let source = frame.source;
        let view = &frame.view;
        let surroundings = &frame.surroundings;
        let plan = &frame.plan;
        let extensions = &frame.extensions;
        let eligibility = &frame.eligibility;
        let node = source.node;
        let model = source.model;

        let camera = *view.camera;
        let raster_camera = *view.raster_camera;

        let raster = view.raster;
        let raster_size = view.raster_size;
        let region = view.region;
        let captured_particles = source.captured_particles();

        let has_particles = captured_particles.is_some() || frame.particle_draw.is_some();
        let lod_fade = frame.geometry.is_some_and(|g| g.lod_fade);
        let objects = frame.objects();
        let probes = surroundings.probes.as_ref();
        let environment = surroundings.environment.as_ref();

        let skybox = surroundings.sky.is_some();
        let fog_background = !surroundings.fog_volumes.is_empty();

        let supersampled = raster_size != ctx.size;
        let scissor = source.viewport.and_then(|v| v.scissor);
        let named_geometry = source.named_geometry();

        let load_color = source.load_color();
        let depthless = view.depthless;

        let eligible_count = eligibility.count;
        let has_geometry = eligible_count != 0;
        let known_inputs = extensions.as_ref().is_none_or(|e| e.managed_world());
        let keep_casters = node.boolean("shadows", false);

        let culled = &masks.culled;
        let mesh_draws = &masks.mesh_draws;
        let visibility = masks.visible();
        let prepared_visibility = masks.prepared();

        let surfaces::SurfacePlan {
            blend,
            depth: depth_prepasses,
            effects,
            transmission,
            samples,
            linked,
        } = surface;
        let weighted = blend.weighted;
        let weighted_meshes = blend.weighted_meshes;
        let needs_volume_depth = transmission.is_some_and(|t| t.needs_depth);

        let surfaces::Sampling {
            count: sample_count,
            snapshot: depth_snapshot,
            soft_direct,
            soft_depth,
        } = samples;
        let multisampling = sample_count.multisampled();

        // The actual sample count determines which intermediate targets can be shared.
        let surfaces = effects.active().then(|| {
            self.screen_lighting.surfaces(
                ctx.device,
                raster_size,
                sample_count,
                effects.indirect.is_some(),
            )
        });

        let lights = &illumination.lights;

        let post_target = plan.post_target(
            source,
            &ctx,
            &mut self.reconstruction,
            &mut self.postprocess,
        );
        let target = post_target.as_ref().unwrap_or(ctx.target);

        let mut capture = transmission.map(|spec| {
            self.transmission
                .prepare(ctx.device, raster_size, output, spec.blur)
        });
        if load_color && let Some((frame, filter, _)) = capture.as_mut() {
            filter.resolve(
                ctx.device,
                ctx.encoder,
                (target, &frame.levels[0]),
                raster_size,
                output.format(),
            );
        }
        let capturing = capture.is_some();
        let defer_direct_sprites =
            view.panels.is_empty() && soft_direct && !capturing && surfaces.is_none();
        let continue_opaque = transmission.is_some_and(|spec| {
            !weighted_meshes
                || spec.writes_depth
                || blend.has_custom_blend
                || depth_prepasses.explicit[1]
        });
        let captured_depth = depth_snapshot.as_ref().filter(|_| needs_volume_depth);

        let pool = attachments::Pool {
            inline_depth: &mut self.inline_depth,
            depth: &mut self.depth,
            sampled_depth: &mut self.sampled_depth,
            continued_color: &mut self.continued_color,
            multisampled_color: &mut self.multisampled_color,
        };
        let attachments::Allocated {
            transparency,
            depth,
            multisampled,
            focus_depth,
        } = attachments::Allocation {
            output,
            size: raster_size,
            retain_depth: plan.retain_depth,
            opaque_prepass: depth_prepasses.opaque(),
            capturing,
            screen: surfaces.is_some(),
            snapshot: depth_snapshot.is_some(),
            defer_direct_sprites,
            mode: attachments::TransparencyMode::select(weighted, linked),
        }
        .allocate(
            pool,
            &mut ctx,
            &frame,
            &mut scene.pipelines,
            &mut self.stats,
            &mut self.transparency,
        );
        let linked_frame = transparency
            .as_ref()
            .and_then(|frame| frame.linked.as_ref());
        self.stats.culled_instances = self
            .stats
            .culled_instances
            .saturating_add((eligible_count - visibility.visible_count()) as u64);

        // Lightmaps and reflection probes partition the visible rows into binding groups.
        let probe_slots = probes
            .zip(objects)
            .filter(|_| has_geometry || !mesh_draws.is_empty())
            .and_then(|(probes, objects)| {
                scene
                    .environment
                    .assignments(probes, objects, camera.layer_mask())
            });
        let has_lightmaps = instances
            .as_ref()
            .is_some_and(|set| set.lightmap_parameters.is_some());
        let partition = probe_slots.is_some() || has_lightmaps;
        let gpu_plan = gpu_plan.or_else(|| {
            if partition || capturing || weighted_meshes {
                return None;
            }
            eligibility.culling(view, source, objects).mixed(
                scene,
                &mut ctx,
                queue,
                &mut self.stats,
                instances.as_ref(),
                culled.as_ref()?,
            )
        });

        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("setup");

        let visibility::DrawPlans {
            color: color_plan,
            depth: depth_plan,
            ao,
            replays: mesh_replays,
        } = masks.plan(
            &mut ctx,
            queue,
            scene,
            &mut self.stats,
            gpu_plan,
            visibility::PlanInputs {
                node,
                instances: instances.as_ref(),
                objects,
                probe_slots: &probe_slots,
                partition,
                depthless,
                weighted_meshes,
                renderables: view.renderables,
                effects,
                diagnostic: source.diagnostic,
                lights,
                environment,
                has_material_probes: surroundings.has_material_probes,
            },
        );

        let sections = raster_camera.sections();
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
        // Sprite shaders use the output before the shadow receiver specialization.
        let sprites = Sprites {
            view: particle_view,
            batches: particles,
            output,
            linked: linked_frame,
            depth,
            section: !sections.is_empty(),
            soft_depth: soft_depth.as_ref(),
            has_particles,
        };

        let parameters = uniforms::CameraParameters::new(
            &frame,
            &illumination,
            output,
            weight_scale,
            ao,
            augment_textures.as_ref(),
        );
        let (uniform_buffer, sky_uniform) = parameters.upload(
            &mut ctx,
            &mut scene.camera_uploads,
            &mut scene.uploads,
            named_geometry.is_none() && (skybox || fog_background),
        );

        let request = frame.shadow_request(&mut self.shadow_cameras, &illumination, particles);
        let has_shadows = request.is_some();

        let casters = auxiliary::Casters {
            prepared: prepared_visibility,
            eligible: eligibility.native.as_deref(),
            shadows: has_shadows,
        };
        if let Some(geometry) = frame.geometry {
            casters.prepare_blends(&mut ctx, geometry, &mut scene.meshes, &mut self.stats);
        }

        let reuse = auxiliary::PoseReuse::for_view(
            &frame,
            &illumination,
            &blend,
            ctx.device,
            auxiliary::ReplayConditions {
                has_shadows,
                has_ao: ao.is_some(),
                capturing,
                screen: surfaces.is_some(),
                has_lightmaps,
                raster,
                known_inputs,
                has_replays: !mesh_replays.is_empty(),
            },
        );
        let shaded_replay = reuse.shaded;

        let poses = casters.prepare_poses(
            &mut ctx,
            queue,
            (
                &mut scene.deformations,
                &mut scene.meshes,
                &mut scene.uploads,
            ),
            objects.map_or(&[][..], Arc::as_ref),
            raster,
            reuse,
        );

        let geometry = poses.bindings(
            &scene.instances,
            instances.as_deref(),
            lod_fade,
            shader_constants,
        );
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("instances");

        let ao_frame = ao.and_then(|settings| {
            let input = poses.occlusion_source(
                &frame,
                instances.as_ref()?,
                culled.as_ref(),
                &scene.meshes.materials.items,
                shader_constants,
            )?;
            Some(
                scene
                    .occlusion
                    .prepare(ctx.device, raster_size, input, raster_camera, settings),
            )
        });

        let draws = instances
            .as_deref()
            .zip(objects)
            .map(|(set, objects)| MeshColorDraws {
                triangles: None,
                set,
                objects,
                visibility,
                geometry,
                plan: color_plan.as_deref(),
                region,
                inline_rect: view.inline_origin.map(|origin| (origin, ctx.size)),
                point_extent: raster_size,
                material_override: None,
            });
        let light_class = lights.lights().len().next_power_of_two() as u32;
        let triangle_eligible = view.supports_triangles(output)
            && self.storage_geometry
            && known_inputs
            && !capturing
            && surfaces.is_none();
        let mut triangles = triangles::TrianglePass {
            view,
            eligible: triangle_eligible,
            scene_depth: depth_prepasses.hiz && depth_prepasses.scene,
            path: self.triangle_path,
            calibration: self.triangle_calibration.as_mut(),
            light_class,
            samples: output.samples(),
            native: &mut scene.triangles,
        };

        // Only the planner can move geometry or occlusion ahead of shadows.
        let joint = triangles.schedule(
            scene
                .planner
                .as_mut()
                .filter(|_| known_inputs && !capturing),
            draws.as_ref(),
            triangles::Schedule {
                lights,
                extensions: extensions.is_some(),
                shadows: has_shadows,
                occlusion: ao_frame.as_ref(),
                samples: ao.map_or(0, |a| a.samples),
                hdr: output.hdr,
            },
        );

        #[cfg(all(xrg_experiment, xrg_live))]
        let joint = if let Some(state) = self.frame_controller.as_mut() {
            state.view(
                scene.planner.as_mut(),
                joint,
                (
                    raster_size,
                    lights.lights().len(),
                    lights.lights().iter().all(|l| l.scope.packed() == 0),
                    node.element_id(),
                    ao.map(|settings| settings.samples),
                    output.hdr,
                    output.sample_count,
                    output.light_ambient,
                    objects.map_or(0, |v| v.len().next_power_of_two()),
                ),
            )
        } else {
            joint
        };

        let mut gpu = MeshEncoder {
            device: ctx.device,
            queue,
            meshes: &mut scene.meshes,
            pipelines: &mut scene.pipelines,
            stats: &mut self.stats,
        };

        let early_triangles = triangles.early(
            &mut ctx,
            &mut gpu,
            joint,
            extensions.is_some(),
            draws.as_ref(),
        );

        let occlusion = auxiliary::OcclusionPass {
            view,
            frame: ao_frame.as_ref().zip(ao),
            draws: draws.as_ref(),
            uniforms: &uniform_buffer,
            depth_plan: depth_plan.as_deref(),
            lod_fade,
        };

        if joint.ao_first {
            occlusion.record(&mut ctx, &mut gpu, &mut scene.occlusion);
        }
        let sampler = scene.shadows.sampler.clone();
        let reuse = scene.planner.as_ref().is_some_and(|p| p.reuse);
        let shadow = scene.shadows.prepare(
            &mut ctx,
            queue,
            gpu.meshes,
            geometry,
            request,
            color_plan.as_deref().filter(|_| keep_casters),
            if reuse && !capturing && known_inputs {
                instances
                    .as_deref()
                    .filter(|set| set.buffer_offsets().is_empty())
                    .map(|set| set.draw_ranges())
            } else {
                None
            },
            extensions.as_ref(),
        );
        let direct_lighting = illumination.directional
            && environment.is_none()
            && probes.is_none()
            && !surroundings.has_material_probes
            && mesh_replays.is_empty()
            && ao_frame.is_none()
            && illumination.fog.color_density[3] == 0.0
            && illumination.specular_aa == 0.0
            && shadow.atlas.slots.iter().all(|&slot| slot == 0);
        let output = ColorOutput {
            direct_lighting,
            compact_view: illumination.compact_view,
            receiver: joint.bind(lights.lights(), shadow.atlas, reuse),
            global_directional_count: illumination.global_directional_count,
            ..output
        };
        let ray_lights = plan.trace_rays.then(|| lights.lights().to_vec());
        let auxiliary::Lighting {
            lights,
            shadow,
            matrices,
            guides,
        } = auxiliary::Lighting::upload(
            &mut ctx,
            gpu.stats,
            (
                &mut scene.lights,
                &mut scene.shadow_uploads,
                &mut scene.uploads,
            ),
            illumination.lights,
            shadow,
            shaded_replay,
        );
        if !joint.ao_first {
            occlusion.record(&mut ctx, &mut gpu, &mut scene.occlusion);
        }

        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("auxiliary");

        // All consumers below sample the same completed shadow and occlusion resources.
        let globals = bindings::Globals {
            device: ctx.device,
            pipelines: &scene.pipelines,
            uniforms: &uniform_buffer,
            lights: &lights,
            matrices: &matrices,
            shadow,
            sampler: &sampler,
            occlusion: ao_frame
                .as_ref()
                .map_or(&scene.occlusion.fallback, |frame| &frame.map),
            background: &scene.background,
            texture_sampler: &scene.background_sampler,
            fallback_depth: &scene.background_depth,
            depth,
            linked_frame,
            augment_slots: scene.pipelines.capture_augment_slots,
            multisampling,
            augment: augment_textures
                .as_ref()
                .map(|a| (a.views.as_slice(), &a.projections)),
        };
        let bind_group = globals.base(
            &mut scene.default_bindings,
            shaded_replay,
            has_shadows || ao_frame.is_some(),
        );

        let screen_sky = surroundings
            .sky
            .as_ref()
            .filter(|_| named_geometry.is_none())
            .and_then(SkyboxInput::screen)
            .map(|input| {
                scene.screen_sky.prepare(
                    &mut scene.environment.sky_programs,
                    (ctx.device, queue, ctx.encoder),
                    raster_size,
                    if sky_uniform.is_some() {
                        *view.culling_camera
                    } else {
                        raster_camera
                    },
                    input,
                )
            });

        let sky_bind_group = globals.sky(sky_uniform.as_ref(), screen_sky.as_ref());
        let transmitted = capture.as_ref().map(|(frame, _, _)| &frame.sampled);
        let transmitted_group =
            transmitted.map(|image| globals.background_group(image, captured_depth, false));
        let resumed_group = transmitted_group.as_ref().unwrap_or(&bind_group);
        let linked_group = linked_frame.map(|_| {
            globals.background_group(
                transmitted.unwrap_or(&scene.background),
                transmitted.and(captured_depth),
                true,
            )
        });
        let lightmaps = draws.as_ref().and_then(|draws| {
            globals.lightmaps(
                &mut scene.lightmaps,
                queue,
                &bind_group,
                draws,
                &mesh_replays,
                depthless,
            )
        });

        self.stats.lightmap_uploads = scene.lightmaps.uploads;
        self.stats.shared_shadow_ranges = scene.shadows.partition_reuses;

        let environment_bindings =
            scene
                .environment
                .bind(ctx.device, queue, ctx.encoder, environment);
        let local_bindings = probe_slots.as_ref().zip(probes).map(|(slots, probes)| {
            scene.environment.local_bindings(
                (ctx.device, queue, ctx.encoder),
                environment,
                probes,
                slots,
                (prepared_visibility, camera.layer_mask()),
                source.target.cubes,
            )
        });
        let local = probe_slots
            .as_deref()
            .zip(local_bindings.as_deref())
            .map(|(slots, bindings)| LocalReflections { slots, bindings });
        let material_probes =
            frame.material_probes(&mut ctx, queue, &mut scene.environment, &masks);
        let panoramas =
            MaterialReflections::new(ctx.device, scene.pipelines.panorama.clone(), environment);
        let reflections = ColorEnvironments {
            fallback: &environment_bindings,
            local: local.as_ref(),
            material: &panoramas,
            probes: &material_probes,
        };
        let global_reflections = ColorEnvironments {
            local: None,
            ..reflections
        };
        let geometry_pass = capture::GeometryPass {
            view,
            output,
            draws: draws.as_ref(),
            globals: &bind_group,
            environment: &environment_bindings,
            reflections,
            global_reflections,
            lightmaps: lightmaps.as_ref(),
            particles,
            zero_data: geometry.zero_data,
        };
        let mut gpu = MeshEncoder {
            device: ctx.device,
            queue,
            meshes: &mut scene.meshes,
            pipelines: &mut scene.pipelines,
            stats: &mut self.stats,
        };
        // Named geometry is a terminal destination. An effect surface is an input to color.
        if let Some(named) = named_geometry {
            geometry_pass.named(
                &mut ctx,
                &mut gpu,
                &mut self.composite_inputs,
                &mut self.spatial_capture,
                capture::NamedTarget {
                    geometry: named,
                    source,
                    clear: surroundings.clear,
                    composite: frame.composite,
                    depth,
                    replays: &mesh_replays,
                },
            );
            return None;
        }
        let skybox_bindings = scene.environment.bind_skybox(
            ctx.device,
            queue,
            ctx.encoder,
            surroundings.sky.as_ref(),
        );

        let ray_surface = plan.trace_rays && ray::needs_surface();
        let effect_surface = geometry_pass.effect_surface(
            &mut ctx,
            &mut gpu,
            &mut self.postprocess,
            &plan.post,
            ray_surface,
            scissor,
        );
        if multisampled.is_some() {
            gpu.stats.multisample_resolves = gpu.stats.multisample_resolves.saturating_add(1);
        }

        let opaque = capture
            .as_ref()
            .map_or(target, |(frame, _, _)| &frame.levels[0]);

        let mut material_depth = depth::MaterialDepth::new(
            view,
            &mut scene.material_depth,
            &gpu,
            source.depth.format,
            &uniform_buffer,
            output,
            depth_prepasses,
        );
        if depth_prepasses.opaque() {
            material_depth.record(
                &mut ctx,
                &mut gpu,
                draws.as_ref(),
                depth::Stage::Opaque(source.depth.initial),
                depth,
            );
        }
        let depth_load = depth_prepasses.color_load(source.depth.initial);
        let blend_after_panels =
            !capturing && (blend.sorted_meshes || blend.direct_models || has_particles);
        let discard_pass = depth::LastUse {
            screen: surfaces.is_some(),
            transparency: transparency.is_some(),
            linked,
            transmission: capturing && continue_opaque,
            panels: !view.panels.is_empty(),
            blend_after_panels,
            deferred_sprites: defer_direct_sprites,
            snapshot: depth_snapshot.is_some(),
        }
        .discard_at(source.depth.discard);
        if discard_pass.is_some() {
            record_capture_depth_discard(gpu.stats, view.stencil);
        }

        let native_triangles = triangles.finish(
            &mut ctx,
            &mut gpu,
            early_triangles,
            draws.as_ref(),
            triangles::DepthInputs {
                pyramid: &mut scene.depth_pyramid,
                texture: depth,
                receiver: extensions.as_ref().and_then(|e| e.receiver_depth.as_ref()),
                indirect: color_plan.as_ref().is_some_and(|p| p.indirect.is_some()),
                lightmapped: lightmaps.is_some(),
            },
        );

        let draws = draws.map(|mut batch| {
            batch.triangles = (!native_triangles.is_empty()).then_some(&native_triangles);
            batch
        });

        let targets = ColorTargets {
            color: target,
            opaque,
            depth,
            multisampled,
            snapshot: depth_snapshot.as_ref(),
            discard: discard_pass,
            keep_samples: source.keep_samples(),
            retain_depth: plan.retain_depth,
            capturing,
            defer_sprites: defer_direct_sprites,
            continue_opaque,
            blend_after_panels,
        };
        let color = ColorPasses {
            view,
            output,
            draws: draws.as_ref(),
            globals: &bind_group,
            environment: &environment_bindings,
            reflections,
            global_reflections,
            lightmaps: lightmaps.as_ref(),
            extensions: extensions.as_ref(),
            sprites,
            zero_data: geometry.zero_data,
            targets,
            blend,
        };

        let background = opaque::Background {
            ordered: surroundings.ordered_skybox,
            skybox,
            fog: fog_background,
            custom_clear: source.depth.custom_clear,
            depth_clear: source.depth.clear,
            load_color,
            screen_sky: screen_sky.is_some(),
            sky_group: sky_bind_group.as_ref(),
            skybox_bindings: skybox_bindings.as_ref(),
            composite: frame.composite,
            ground_grid: source.ground_grid,
        };
        let has_composites = background.has_composites(color.extensions);
        let mut opaque_stage = opaque::OpaqueStage {
            color: &color,
            background,
            surfaces: surfaces.as_ref(),
            has_composites,
            composites: &mut self.composite_inputs,
            grid: &mut self.grid,
        };
        let (mut pass, opaque_output) = opaque_stage.begin(
            ctx.encoder,
            ctx.size,
            surroundings.clear,
            depth_load,
            source.load_shared(),
            effects,
        );
        opaque_stage.before_meshes(&mut gpu, &mut pass, opaque_output, &mesh_replays);
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("bindings");
        let mut cache = opaque::MeshCacheState {
            planner: scene.planner.as_mut(),
            opaque: &mut scene.opaque_bundles,
            transparent: &mut scene.transparent_bundles,
            #[cfg(any(target_os = "ios", all(test, not(target_arch = "wasm32"))))]
            first_draw: self.first_draw.as_mut(),
        };
        opaque_stage.record_meshes(
            &mut gpu,
            &mut pass,
            opaque_output,
            &mut cache,
            &mut self.particles,
            opaque::Replay {
                known_inputs,
                shaded_replay,
                has_shadows,
                has_occlusion: ao_frame.is_some(),
            },
        );
        drop(pass);

        color.resolve(
            &mut gpu,
            &mut ctx,
            &mut material_depth,
            blending::Resolve {
                opaque_depth: &mut self.opaque_depth,
                particles: &mut self.particles,
                lighting: &mut self.screen_lighting,
                spatial: &mut self.spatial_capture,
                surfaces: surfaces.as_ref(),
                effects,
                volume_depth: needs_volume_depth,
                transmission: capture,
                transparency: transparency.as_ref(),
                resumed: resumed_group,
                linked: linked_group.as_ref(),
                multisample: source.multisample,
            },
        );

        if let Some(extensions) = frame.extensions {
            extensions.render(&mut ctx, queue, (target, output.format()), depth);
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("color");
        #[cfg(all(xrg_experiment, xrg_live))]
        if trace_stages.enabled() {
            trace_stages.pipelines(gpu.pipelines.cached_draw_pipelines());
        }

        // Leave the scene caches behind before resolving the display and its overlays.
        let plan = frame.plan;
        let motion_history =
            presentation::motion_history(source.sample(), plan.reconstruction.as_ref());
        let motion = motion_history.and_then(|history| {
            view.record_motion(
                &mut gpu,
                &mut ctx,
                &mut self.motion,
                &mut history.borrow_mut(),
                draws.as_ref().zip(objects),
                plan.reconstruction.is_some(),
            )
        });
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("motion");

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
        let composited = skybox
            || fog_background
            || weighted
            || capturing
            || !view.panels.is_empty()
            || has_composites
            || has_particles
            || source.ground_grid.is_some();
        display.set_identity_region(load_color, supersampled, effects, composited);
        if plan.trace_rays
            && let Some(objects) = objects
        {
            display.trace(
                self,
                &mut ctx,
                queue,
                display::RayScene {
                    path: frame.path,
                    model: model.map(Arc::as_ref),
                    objects,
                    models: source.models,
                    source_filter: source.source_filter,
                    lod_fade,
                    lights: ray_lights.as_deref().unwrap_or_default(),
                    ray_surface,
                },
            );
        }
        let prepared = display.resolve(self, &mut ctx, queue, plan.reconstruction);
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("display");
        view.debug_overlays(
            self,
            &mut ctx,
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
