//! Prepare poses once for all consumers. The light and occlusion textures
//! become bind groups here. Their mutable caches can then be released.
use super::*;
use xrack_runtime::{ImageIdentity, PhysicsDebugVertex};

pub(super) struct LightingInputs<'a> {
    pub illumination: surfaces::Illumination,
    pub augment_textures: Option<bindings::Augment>,
    pub weight_scale: f32,
    pub particles: &'a ParticleBatches,
    pub shadow_cameras: &'a mut shadow_debug::FrozenCameras,
    pub targets: &'a attachments::Targets<'a>,
    pub screen_lighting: &'a mut ScreenLighting,
    #[cfg(xrg_live)]
    pub controller: Option<&'a mut xrg_frame::Controller>,
    #[cfg(xrg_live)]
    pub trace: &'a mut xrg_frame::Stages,
}

pub(super) struct Shading<'a> {
    pub poses: auxiliary::Poses,
    pub early: Option<render_world::triangles::Draws>,
    pub output: ColorOutput<'a>,
    pub uniforms: wgpu::Buffer,
    pub base: wgpu::BindGroup,
    pub lightmaps: Option<HashMap<(ImageIdentity, bool), wgpu::BindGroup>>,
    pub sky: Option<wgpu::BindGroup>,
    pub screen_sky: bool,
    pub transmitted: Option<wgpu::BindGroup>,
    pub linked: Option<wgpu::BindGroup>,
    pub replay: opaque::Replay,
    pub ray_lights: Option<ray::FrameLights>,
    pub guides: Option<Arc<[PhysicsDebugVertex]>>,
}

impl<'a> Passes<'_, 'a> {
    pub(super) fn lighting(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        scene: &mut SceneGpu,
        stats: &mut SceneDrawStats,
        calibration: Option<&mut render_world::calibration::Calibration>,
        input: LightingInputs<'_>,
    ) -> Shading<'a> {
        let LightingInputs {
            illumination,
            augment_textures,
            weight_scale,
            particles,
            shadow_cameras,
            targets,
            screen_lighting,
            #[cfg(xrg_live)]
            controller,
            #[cfg(xrg_live)]
                trace: trace_stages,
        } = input;
        let frame = &*self.frame;
        let queue = self.queue;
        let output = self.output;
        let source = frame.source;
        let view = &frame.view;
        let surroundings = &frame.surroundings;
        let plan = &frame.plan;
        let extensions = &frame.extensions;
        let eligibility = &frame.eligibility;
        let raster = view.raster;
        let raster_size = view.raster_size;
        let raster_camera = *view.raster_camera;
        let objects = frame.objects();
        let probes = surroundings.probes.as_ref();
        let environment = surroundings.environment.as_ref();
        let skybox = surroundings.sky.is_some();
        let fog_background = !surroundings.fog_volumes.is_empty();
        let named_geometry = source.named_geometry();
        let known_inputs = self.known_inputs;
        let keep_casters = self.keep_casters;
        let depthless = view.depthless;
        let lod_fade = self.lod_fade;
        let rows = &self.rows;
        let instances = rows.instances;
        let shader_constants = rows.shader_constants;
        let prepared_visibility = rows.masks.prepared();
        let culled = &rows.masks.culled;
        let color_plan = &rows.plans.color;
        let depth_plan = &rows.plans.depth;
        let mesh_replays = &rows.plans.replays;
        let ao = rows.plans.ao;
        let has_lightmaps = instances.is_some_and(|set| set.lightmap_parameters.is_some());
        let capturing = targets.capture.is_some();
        let blend = &self.surface.blend;
        let lights = &illumination.lights;
        let parameters = uniforms::CameraParameters::new(
            frame,
            &illumination,
            output,
            weight_scale,
            ao,
            augment_textures.as_ref(),
        );
        let (uniform_buffer, sky_uniform) = parameters.upload(
            ctx,
            &mut scene.camera_uploads,
            &mut scene.uploads,
            named_geometry.is_none() && (skybox || fog_background),
        );

        let request = frame.shadow_request(shadow_cameras, &illumination, particles);
        let has_shadows = request.is_some();

        let casters = auxiliary::Casters {
            prepared: prepared_visibility,
            eligible: eligibility.native.as_deref(),
            shadows: has_shadows,
        };
        if let Some(geometry) = frame.geometry {
            casters.prepare_blends(ctx, geometry, &mut scene.meshes, stats);
        }

        let reuse = auxiliary::PoseReuse::for_view(
            frame,
            &illumination,
            blend,
            scene.uploads.replay,
            auxiliary::ReplayConditions {
                has_shadows,
                has_ao: ao.is_some(),
                capturing,
                screen: targets.screen.is_some(),
                has_lightmaps,
                raster,
                known_inputs,
                has_replays: !mesh_replays.is_empty(),
            },
        );
        let shaded_replay = reuse.shaded;

        let poses = casters.prepare_poses(
            ctx,
            queue,
            (
                &mut scene.deformations,
                &mut scene.meshes,
                &mut scene.uploads,
            ),
            // The draw plan already checked every mesh for skin and morph inputs.
            objects
                .filter(|_| !instances.is_some_and(|set| set.rigid_stream()))
                .map_or(&[][..], Arc::as_ref),
            raster,
            reuse,
        );

        let skeletons = &scene.deformations.skeletons;
        stats.skeleton_dispatches = skeletons.dispatches;
        stats.skeleton_hits = skeletons.hits;
        stats.skeleton_palettes = skeletons.palettes;
        stats.skeleton_bytes = skeletons.bytes;
        let geometry = poses.bindings(
            &scene.instances,
            instances.map(Arc::as_ref),
            lod_fade,
            shader_constants,
        );
        #[cfg(xrg_live)]
        trace_stages.mark("instances");

        let ao_frame = ao.and_then(|settings| {
            let input = poses.occlusion_source(
                frame,
                instances?,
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

        let draws = rows.draws(frame, geometry, ctx.size);
        let mut triangles = self.triangle_pass(&mut scene.triangles, calibration);
        if crate::feature_profile::active() {
            use crate::feature_profile::decision;
            if !known_inputs || capturing {
                decision(
                    "forward",
                    if capturing {
                        "capture boundary"
                    } else {
                        "opaque extension"
                    },
                );
            }
            if source.node.boolean("ambient-occlusion", false) && ao_frame.is_none() {
                decision(
                    "ambient-occlusion",
                    if self
                        .surface
                        .effects
                        .indirect
                        .is_some_and(|v| v.occlusion > 0.)
                    {
                        "occlusion supplied by GI"
                    } else {
                        "no eligible receiver"
                    },
                );
            }
            if source
                .node
                .boolean("screen-space-global-illumination", false)
                && self.surface.effects.indirect.is_none()
            {
                decision("screen-gi", "no eligible surface or depth");
            }
            if source.groups().geometry_path().is_some() && !triangles.eligible {
                decision(
                    "geometry",
                    if self.surface.effects.active() && self.output.samples() > 1 {
                        "multisample screen attachments"
                    } else {
                        "incompatible geometry path"
                    },
                );
            }
        }
        // Only the planner can move geometry or occlusion ahead of shadows.
        let (joint, forward) = triangles.schedule(
            ctx.device,
            scene
                .planner
                .as_mut()
                .filter(|_| known_inputs && !capturing),
            draws.as_ref(),
            triangles::Schedule {
                lights,
                extensions: extensions.is_some(),
                groups: source.groups(),
                indirect: self.surface.effects.indirect_group(),
                shadows: has_shadows,
                occlusion: ao_frame.as_ref(),
                samples: ao.map_or(0, |a| a.samples),
                hdr: output.hdr,
            },
        );

        #[cfg(xrg_live)]
        let joint = if let Some(state) = controller {
            state.view(
                scene.planner.as_mut(),
                ctx.device,
                &mut scene.pipelines,
                joint,
                (
                    raster_size,
                    lights.lights().len(),
                    lights.lights().iter().all(|l| l.scope.packed() == 0),
                    source.node.element_id(),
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

        // The view controller decides whether to expose a reorderable
        // branch. In a complete live region hand the declaration order to
        // the window compiler, so its decision reaches the actual commands.
        // A serial trial must keep its chosen order.
        let late = frame
            .table_draw
            .map_or(&[][..], |draw| draw.after_shadows.as_slice());
        let full_ao = forward.is_some()
            && extensions.is_none()
            && ao_frame
                .as_ref()
                .is_some_and(|f| f.depth_dirty && f.softening_dirty);
        let queue_grid = full_ao
            && crate::viewport_gpu_timing::deferred::queue_enabled(ctx.encoder)
            && super::super::lighting::gpu_masks(ctx.device, lights.lights().len());
        let schedule_ao = joint.ao_first
            && full_ao
            && has_shadows
            && late.is_empty()
            && crate::viewport_gpu_timing::deferred::active(ctx.encoder)
            && !super::super::lighting::gpu_masks(ctx.device, lights.lights().len());
        let joint = screen_lighting.plan_forward(
            extensions
                .as_ref()
                .filter(|e| e.managed_world())
                .map_or(&[], |e| e.world_regions.as_slice()),
            forward,
            render_world::Plan {
                ao_first: joint.ao_first && !schedule_ao && !queue_grid,
                ..joint
            },
            ao_frame.as_ref(),
            targets.screen.as_ref(),
            targets.allocated.depth,
        );
        let mut gpu = MeshEncoder {
            device: ctx.device,
            queue,
            meshes: &mut scene.meshes,
            pipelines: &mut scene.pipelines,
            stats,
        };

        // Only the early resident classifier is independent of current
        // depth. Late Hi-Z consumers keep their original encoder boundary.
        let geometry_block = (joint.geometry_first
            && extensions.is_none()
            && crate::viewport_gpu_timing::deferred::queue_enabled(ctx.encoder)
            && (has_shadows || full_ao))
            .then(|| crate::viewport_gpu_timing::deferred::consecutive(ctx.encoder));
        let early_triangles = triangles.early(
            ctx,
            &mut gpu,
            joint,
            extensions.is_some(),
            draws.as_ref(),
            screen_lighting,
        );

        let occlusion = auxiliary::OcclusionPass {
            view,
            frame: ao_frame.as_ref().zip(ao),
            draws: draws.as_ref(),
            uniforms: &uniform_buffer,
            depth_plan: depth_plan.as_deref(),
            lod_fade,
        };

        // A full AO refresh owns its depth and both maps. Its commands
        // can share a recording region with native, non-extension shadows.
        // Partial updates may copy history between dispatches.
        let auxiliary_block = (full_ao && (schedule_ao || joint.ao_first))
            .then(|| crate::viewport_gpu_timing::deferred::consecutive(ctx.encoder))
            .flatten();
        if joint.ao_first {
            crate::feature_profile::record("ambient-occlusion", "early", || {
                occlusion.record(ctx, &mut gpu, &mut scene.occlusion)
            });
        }
        let sampler = scene.shadows.sampler.clone();
        let reuse = scene.planner.as_ref().is_some_and(|p| p.reuse);
        let shadow_marker = has_shadows
            .then(|| crate::feature_profile::begin("shadows"))
            .flatten();
        let shadow_phase = crate::viewport_gpu_timing::deferred::group(
            crate::rdg::PassKind::View(xrack_runtime::scene3d::forward_view::Pass::Shadow),
            &[],
        );
        let shadow = scene.shadows.prepare(
            ctx,
            queue,
            gpu.meshes,
            geometry,
            request,
            color_plan
                .as_deref()
                .filter(|_| keep_casters && late.is_empty()),
            if reuse && !capturing && known_inputs {
                instances
                    .filter(|set| set.buffer_offsets().is_empty())
                    .map(|set| set.draw_ranges())
            } else {
                None
            },
            extensions.as_ref(),
        );
        drop(shadow_phase);
        if let Some(m) = shadow_marker {
            m.finish("shadow atlas", None, 0);
        }
        let writes = shadow.writes;
        // Keep the next light-table upload outside the verified region.
        if schedule_ao {
            crate::feature_profile::record("ambient-occlusion", "late", || {
                occlusion.record(ctx, &mut gpu, &mut scene.occlusion)
            });
        }
        drop(auxiliary_block);
        drop(geometry_block);
        for job in late {
            job.encode(ctx.encoder);
        }
        let direct_lighting = illumination.directional
            && environment.is_none()
            && probes.is_none()
            && !surroundings.has_material_probes
            && mesh_replays.is_empty()
            && ao_frame.is_none()
            && illumination.fog.color_density[3] == 0.0
            && illumination.specular_aa == 0.0
            && shadow.atlas.slots.iter().all(|&slot| slot == 0);
        let receiver = joint.bind(lights.lights(), shadow.atlas, reuse);
        // Only compare a receiver that survived the actual atlas and light
        // checks. The general shader reads exactly the same PCF tap pattern.
        let receiver = if receiver.taps != 0
            && !capturing
            && known_inputs
            && crate::optimization::setting("XRACK_XRG_VIEW").is_err()
        {
            crate::specialization::Family::new(
                "shadow receiver",
                1,
                ("specialized", receiver),
                ("general", Default::default()),
            )
            .choose_frame(
                raster_size,
                (
                    receiver,
                    lights.lights().len(),
                    source.node.element_id(),
                    output.hdr,
                    output.sample_count,
                    objects.map_or(0, |v| v.len().next_power_of_two()),
                ),
            )
        } else {
            receiver
        };
        let output = ColorOutput {
            direct_lighting,
            compact_view: illumination.compact_view,
            receiver,
            global_directional_count: illumination.global_directional_count,
            ..output
        };
        let ray_lights = plan.trace_rays.then(|| ray::RasterLighting {
            lights: lights.lights().to_vec(),
            ambient: lights.viewport_ambient(),
            fog: [
                illumination.fog.color_density,
                illumination.fog.depth,
                illumination.fog.height,
            ],
            background: surroundings.rgb.map(|v| v as f32),
            probe: None,
            mapped: shadow.atlas.slots[..lights.lights().len()]
                .iter()
                .map(|&slot| slot != 0)
                .collect(),
            occlusion: ao_frame.is_some(),
        });
        // Direct camera batches can replay the same bindings when only
        // illumination changes. Retained views keep their immutable sets.
        let storage = if shaded_replay {
            auxiliary::LightStorage::Shaded {
                cache_rendering: source.node.boolean("cache-rendering", false),
            }
        } else if super::super::lighting::gpu_masks(ctx.device, lights.lights().len())
            || scene.uploads.replay
                && direct_lighting
                && illumination.global_directional_count.is_some()
                && !view.offscreen
                && !view.depthless
                && view.inline_origin.is_none()
                && !source.node.boolean("cache-rendering", false)
                && (illumination.compact_view
                    || rows
                        .plans
                        .color
                        .as_ref()
                        .is_some_and(|plan| plan.indirect.is_some()))
        {
            auxiliary::LightStorage::Direct
        } else {
            auxiliary::LightStorage::Immutable
        };
        let auxiliary::Lighting {
            lights,
            mut clusters,
            shadow,
            matrices,
            guides,
        } = auxiliary::Lighting::upload(
            ctx,
            gpu.stats,
            (
                &mut scene.lights,
                &mut scene.shadow_uploads,
                &mut scene.uploads,
            ),
            illumination.lights,
            shadow,
            storage,
        );
        let clusters_first = screen_lighting.bind_lighting(
            has_shadows.then_some((shadow, writes)),
            &lights,
            clusters.as_ref().map(|job| job.bytes()),
            queue_grid,
            raster_size,
            (source.node.element_id(), output.sample_count),
        );
        let cluster_block = (clusters.is_some() && full_ao && !joint.ao_first && !schedule_ao)
            .then(|| crate::viewport_gpu_timing::deferred::consecutive(ctx.encoder));
        if clusters_first && let Some(job) = clusters.take() {
            job.record(ctx.encoder);
        }
        if !joint.ao_first && !schedule_ao {
            if ao.is_some() {
                crate::feature_profile::record("ambient-occlusion", "late", || {
                    occlusion.record(ctx, &mut gpu, &mut scene.occlusion)
                });
            } else {
                occlusion.record(ctx, &mut gpu, &mut scene.occlusion);
            }
        }

        if let Some(job) = clusters {
            job.record(ctx.encoder);
        }
        drop(cluster_block);
        #[cfg(xrg_live)]
        trace_stages.mark("auxiliary");

        let depth = targets.allocated.depth;
        let linked_frame = targets
            .allocated
            .transparency
            .as_ref()
            .and_then(|t| t.linked.as_ref());
        let multisampling = self.surface.samples.count.multisampled();
        let capture = &targets.capture;
        let captured_depth = self
            .surface
            .samples
            .snapshot
            .as_ref()
            .filter(|_| self.needs_volume_depth());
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
                mesh_replays,
                depthless,
            )
        });

        stats.lightmap_uploads = scene.lightmaps.uploads;
        stats.resident_shadow_fits = scene.shadows.gpu_fits;
        stats.shared_shadow_ranges = scene.shadows.partition_reuses;

        Shading {
            poses,
            early: early_triangles,
            output,
            uniforms: uniform_buffer,
            sky: sky_bind_group,
            screen_sky: screen_sky.is_some(),
            transmitted: transmitted_group,
            linked: linked_group,
            lightmaps: lightmaps.map(|l| l.mapped),
            base: bind_group,
            replay: opaque::Replay {
                supported: scene.uploads.replay,
                known_inputs,
                shaded_replay,
                has_shadows,
                has_occlusion: ao_frame.is_some(),
            },
            guides,
            ray_lights: ray_lights.map(|state| ray::FrameLights {
                state,
                buffer: lights.clone(),
            }),
        }
    }
}
