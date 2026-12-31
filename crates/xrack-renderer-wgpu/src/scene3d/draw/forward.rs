//! The forward pass consumes prepared lighting. A named geometry capture
//! ends here. A viewport produces display inputs after its final color write.
use super::*;

pub(super) struct ColorInputs<'a> {
    pub builds: Option<&'a crate::viewport_gpu_timing::BundleBuilds>,
    pub particles: &'a mut ParticlePipelines,
    pub batches: &'a ParticleBatches,
    pub particle_view: Option<&'a wgpu::Buffer>,
    pub target: &'a wgpu::TextureView,
    pub targets: attachments::Targets<'a>,
    pub calibration: Option<&'a mut render_world::calibration::Calibration>,
    pub composite_inputs: &'a mut CompositeInputs,
    pub spatial_capture: &'a mut spatial_capture::PanelDraws,
    pub postprocess: &'a mut PostProcess,
    pub opaque_depth: &'a mut OpaqueDepth,
    pub screen_lighting: &'a mut ScreenLighting,
    pub motion: &'a mut MotionPass,
    pub grid: &'a mut Option<grid::GridPass>,
    #[cfg(any(
        target_os = "ios",
        target_os = "windows",
        all(test, not(target_arch = "wasm32"))
    ))]
    pub first_draw: Option<&'a mut first_draw::Batch>,
    #[cfg(xrg_live)]
    pub trace: &'a mut xrg_frame::Stages,
}

impl Passes<'_, '_> {
    pub(super) fn forward(
        self,
        ctx: &mut GpuPaintContext<'_>,
        scene: &mut SceneGpu,
        stats: &mut SceneDrawStats,
        shading: lighting::Shading<'_>,
        input: ColorInputs<'_>,
    ) -> Option<display::Completed> {
        let frame = &*self.frame;
        let queue = self.queue;
        let source = frame.source;
        let view = &frame.view;
        let surroundings = &frame.surroundings;
        let plan = &frame.plan;
        let extensions = &frame.extensions;
        let objects = frame.objects();
        let skybox = surroundings.sky.is_some();
        let fog_background = !surroundings.fog_volumes.is_empty();
        let scissor = source.viewport.and_then(|v| v.scissor);
        let named_geometry = source.named_geometry();
        let load_color = source.load_color();
        let masks = self.rows.masks;
        let prepared_visibility = masks.prepared();
        let probes = surroundings.probes.as_ref();
        let environment = surroundings.environment.as_ref();
        let camera = view.camera;
        let probe_slots = &self.rows.probe_slots;
        let mesh_replays = &self.rows.plans.replays;
        let color_plan = &self.rows.plans.color;
        let depth_prepasses = self.surface.depth;
        let effects = self.surface.effects;

        let blend = self.surface.blend;
        let weighted = blend.weighted;
        let depth_snapshot = &self.surface.samples.snapshot;
        let soft_depth = &self.surface.samples.soft_depth;
        let needs_volume_depth = self.needs_volume_depth();
        let target = input.target;
        let attachments::Targets {
            allocated,
            screen: surfaces,
            capture,
            defer_sprites: defer_direct_sprites,
            continue_opaque,
        } = input.targets;
        let attachments::Allocated {
            transparency,
            depth,
            multisampled,
            focus_depth,
        } = allocated;
        let capturing = capture.is_some();
        let linked_frame = transparency.as_ref().and_then(|t| t.linked.as_ref());
        let lighting::Shading {
            poses,
            early: early_triangles,
            output,
            uniforms: uniform_buffer,
            base: bind_group,
            lightmaps,
            sky: sky_bind_group,
            screen_sky,
            transmitted,
            linked: linked_group,
            replay,
            guides,
            mut ray_lights,
        } = shading;
        let lightmaps = lightmaps.map(|mapped| LightmapBindings {
            base: &bind_group,
            mapped,
        });
        let resumed_group = transmitted.as_ref().unwrap_or(&bind_group);
        let geometry = poses.bindings(
            &scene.instances,
            self.rows.instances.map(Arc::as_ref),
            self.lod_fade,
            self.rows.shader_constants,
        );
        let draws = self.rows.draws(frame, geometry, ctx.size);
        let particles = input.batches;
        let has_particles = frame.particle_draw.is_some() || source.captured_particles().is_some();
        #[cfg(xrg_live)]
        let trace_stages = input.trace;
        let mut triangles = self.triangle_pass(&mut scene.triangles, input.calibration);
        // Sprite shaders use the output before the shadow receiver specialization.
        let sprites = Sprites {
            view: input.particle_view,
            batches: particles,
            output: self.output,
            linked: linked_frame,
            depth,
            section: !view.raster_camera.sections().is_empty(),
            soft_depth: soft_depth.as_ref(),
            has_particles,
        };
        let (environment_bindings, probe_view) =
            scene
                .environment
                .bind(ctx.device, queue, ctx.encoder, environment);
        if let Some(rays) = &mut ray_lights {
            rays.state.probe = Some(scene.environment.ray_probe(probe_view, environment));
        }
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
        let material_probes = frame.material_probes(ctx, queue, &mut scene.environment, masks);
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
            stats,
        };
        // Named geometry is a terminal destination. An effect surface is an input to color.
        if let Some(named) = named_geometry {
            geometry_pass.named(
                ctx,
                &mut gpu,
                input.composite_inputs,
                input.spatial_capture,
                capture::NamedTarget {
                    geometry: named,
                    source,
                    clear: surroundings.clear,
                    composite: frame.composite,
                    depth,
                    replays: mesh_replays,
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

        let mut material_depth = depth::MaterialDepth::new(
            view,
            &mut scene.material_depth,
            &gpu,
            source.depth.format,
            &uniform_buffer,
            output,
            depth_prepasses,
        );
        let ray_surface = plan.trace_rays && ray::needs_surface();
        let effect_surface = geometry_pass.effect_surface(
            ctx,
            &mut gpu,
            input.postprocess,
            &plan.post,
            ray_surface,
            scissor,
            &mut material_depth,
        );
        if multisampled.is_some() {
            gpu.stats.multisample_resolves = gpu.stats.multisample_resolves.saturating_add(1);
        }

        let opaque = capture
            .as_ref()
            .map_or(target, |(frame, _, _)| &frame.levels[0]);

        if depth_prepasses.opaque() {
            material_depth.record(
                ctx,
                &mut gpu,
                draws.as_ref(),
                depth::Stage::Opaque(source.depth.initial),
                depth,
            );
        }
        let depth_load = depth_prepasses.color_load(source.depth.initial);
        let blend_after_panels =
            !capturing && (blend.sorted_meshes || blend.direct_models || has_particles);

        use blending::Step;
        let sequence = blending::Sequence {
            steps: [
                depth_snapshot.as_ref().map(Step::Snapshot),
                defer_direct_sprites.then_some(Step::SoftParticles),
                surfaces.as_ref().map(Step::Screen),
                (!view.panels.is_empty()).then_some(Step::Panels),
                capture.map(Step::Transmission),
                transparency.as_ref().map(Step::Transparency),
            ],
        };
        let discard_pass =
            sequence.discard_at(source.depth.discard, blend_after_panels, continue_opaque);
        if discard_pass.is_some() {
            record_capture_depth_discard(gpu.stats, view.stencil);
        }

        let native_triangles = triangles.finish(
            ctx,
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
            input.screen_lighting,
        );

        // Reuse the current depth prepass and the world's multisample-aware
        // pyramid. Keep the original preparation for shadows and queries.
        let refinement = if !scene.instances.reference
            && depth_prepasses.requested
            && depth_prepasses.scene
            && depth_prepasses.hiz
            && frame.eligibility.gpu_allowed
            && frame.eligibility.native.is_none()
            && native_triangles.is_empty()
            && !capturing
            && !self.keep_casters
            && view.region == CaptureRegion::Full
            && view.stencil.is_none()
            && view.pipeline == CapturePipelineState::default()
            && view.raster_camera.sections().is_empty()
            && view.culling_camera.frustum_culling(source.node)
            && lightmaps.is_none()
            && color_plan.as_ref().is_some_and(|p| p.indirect.is_some())
            && let Some((set, objects)) = self.rows.instances.zip(objects)
        {
            scene.depth_visibility.refine(
                (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                (set, objects),
                gpu.meshes,
                (&mut scene.depth_pyramid, depth),
                (view.raster_camera, view.raster_size),
                gpu.stats,
            )
        } else {
            None
        };
        let draws = draws.map(|mut batch| {
            if let Some(plan) = refinement.as_deref() {
                batch.plan = Some(plan);
            }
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
            screen_sky,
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
            composites: input.composite_inputs,
            grid: input.grid,
        };
        // A direct screen resolve contains only the opaque draw and the
        // lighting passes. Depth snapshots, transmission and panels are cuts.
        let screen_only = sequence
            .steps
            .iter()
            .flatten()
            .all(|s| matches!(s, blending::Step::Screen(_)));
        let block =
            screen_only.then(|| crate::viewport_gpu_timing::deferred::consecutive(ctx.encoder));
        let forward_phase = crate::viewport_gpu_timing::deferred::Producer::Forward.enter();
        let (mut pass, opaque_output) = opaque_stage.begin(
            ctx.encoder,
            ctx.size,
            surroundings.clear,
            depth_load,
            source.load_shared(),
            effects,
        );
        opaque_stage.before_meshes(&mut gpu, &mut pass, opaque_output, mesh_replays);
        #[cfg(xrg_live)]
        trace_stages.mark("bindings");
        let mut cache = opaque::MeshCacheState {
            builds: input.builds,
            planner: scene.planner.as_mut(),
            opaque: &mut scene.opaque_bundles,
            transparent: &mut scene.transparent_bundles,
            #[cfg(any(
                target_os = "ios",
                target_os = "windows",
                all(test, not(target_arch = "wasm32"))
            ))]
            first_draw: input.first_draw,
        };
        opaque_stage.record_meshes(
            &mut gpu,
            &mut pass,
            opaque_output,
            &mut cache,
            input.particles,
            replay,
        );
        drop(pass);
        drop(forward_phase);
        if let Err(error) = color.resolve(
            &mut gpu,
            ctx,
            &mut material_depth,
            blending::Resolve {
                opaque_depth: input.opaque_depth,
                particles: input.particles,
                lighting: input.screen_lighting,
                spatial: input.spatial_capture,
                sequence,
                effects,
                volume_depth: needs_volume_depth,

                resumed: resumed_group,
                linked: linked_group.as_ref(),
                multisample: source.multisample,
            },
        ) {
            tracing::error!(%error, "Could not resolve screen lighting");
            return None;
        }
        drop(block);

        if let Some(extensions) = self.frame.extensions.take() {
            extensions.render(ctx, queue, (target, output.format()), depth);
        }
        #[cfg(xrg_live)]
        trace_stages.mark("color");
        #[cfg(xrg_live)]
        if trace_stages.enabled() {
            trace_stages.pipelines(gpu.pipelines.cached_draw_pipelines());
        }

        let plan = &self.frame.plan;
        let view = &self.frame.view;
        let motion_history =
            presentation::motion_history(source.sample(), plan.reconstruction.as_ref())
                .or(plan.ray_motion.as_ref());
        let motion = motion_history.and_then(|history| {
            view.record_motion(
                &mut gpu,
                ctx,
                input.motion,
                &mut history.borrow_mut(),
                draws.as_ref().zip(objects),
                plan.reconstruction.is_some(),
            )
        });
        #[cfg(xrg_live)]
        trace_stages.mark("motion");
        let composited = skybox
            || fog_background
            || weighted
            || capturing
            || !view.panels.is_empty()
            || has_composites
            || has_particles
            || source.ground_grid.is_some();

        Some(display::Completed {
            focus_depth,
            effect_surface,
            motion,
            composited,
            ray_surface,
            ray_lights,
            guides,
            effects,
        })
    }
}
