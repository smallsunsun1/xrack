//! Plan camera visibility once. Extensions can take over rows in the native
//! color stream without removing them from shadows, picking or pose uploads.
use super::*;

pub(super) struct Culling<'a> {
    pub view: &'a View<'a>,
    pub node: &'a Node,
    pub objects: Option<&'a Arc<[SceneObject]>>,
    pub filter: &'a Option<Arc<SceneVisibility>>,
    pub gpu_allowed: bool,
}

impl Culling<'_> {
    fn gpu_culling(&self) -> bool {
        self.gpu_allowed
            && self.view.culling_camera.sections().is_empty()
            && self.view.culling_camera.frustum_culling(self.node)
    }

    // A fully contained rigid draw needs no compaction. Keep the original
    // rows so the color pass can share a camera-facing index list.
    fn fully_inside(
        &self,
        scene: &mut SceneGpu,
        ctx: &GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        instances: Option<&Arc<InstanceSet>>,
    ) -> bool {
        if self.filter.is_none()
            && self.gpu_culling()
            && self.view.raster == RasterMode::Fill
            && self.view.region == CaptureRegion::Full
            && SceneUploads::supported(ctx.device)
            && let Some((set, objects)) = instances.zip(self.objects)
            && set.supports_gpu_frustum()
            && !set
                .draw_ranges()
                .iter()
                .any(|range| !objects[range.start as usize].instance_lods().is_empty())
            && let Some(view) =
                orthographic_indices::View::new(self.view.culling_camera, self.view.raster_size)
        {
            set.draw_ranges().iter().all(|range| {
                let slice = &objects[range.start as usize..range.end as usize];
                slice.len() >= orthographic_indices::MIN_INSTANCES
                    && scene
                        .meshes
                        .get(ctx.device, queue, &slice[0].mesh)
                        .orthographic_indices
                        .covers_batch(view, slice)
            })
        } else {
            false
        }
    }

    pub(super) fn frustum(
        &self,
        scene: &mut SceneGpu,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        stats: &mut SceneDrawStats,
        instances: Option<&Arc<InstanceSet>>,
    ) -> Option<Arc<ColorPlan>> {
        if self.filter.is_some() || !self.gpu_culling() {
            return None;
        }
        let (set, objects) = instances.zip(self.objects)?;
        if set.supports_gpu_frustum()
            && let Some(plan) = scene
                .instances
                .lod_plan(
                    (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                    set,
                    objects,
                    &mut scene.meshes,
                    self.view.culling_camera,
                    stats,
                )
                .or_else(|| {
                    scene.instances.frustum_plan(
                        (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                        set,
                        objects,
                        &mut scene.meshes,
                        self.view.culling_camera,
                        stats,
                    )
                })
        {
            if scene.instances.hit {
                stats.xrg_visibility_hits += 1;
            } else {
                stats.gpu_frustum_batches += plan.draws.len() as u64;
                stats.gpu_frustum_dispatches += 1;
                stats.gpu_frustum_candidates += objects.len() as u64;
            }
            return Some(plan);
        }
        // Rigid streams can stay on the device if no CPU pass needs the mask.
        if instances::batch_materials()
            && !self.node.boolean("ambient-occlusion", false)
            && !self.node.boolean("shadows", false)
            && set.rigid_stream()
        {
            return scene.instances.mixed_plan(
                (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                (set, objects.as_ref()),
                (None, None),
                &mut scene.meshes,
                self.view.culling_camera,
                stats,
            );
        }
        None
    }

    pub(super) fn mixed(
        &self,
        scene: &mut SceneGpu,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        stats: &mut SceneDrawStats,
        instances: Option<&Arc<InstanceSet>>,
        mask: &Arc<SceneVisibility>,
    ) -> Option<Arc<ColorPlan>> {
        if !self.gpu_culling() {
            return None;
        }
        let (set, objects) = instances.zip(self.objects)?;
        scene.instances.mixed_plan(
            (ctx.device, queue, ctx.encoder, &mut scene.uploads),
            (set, objects.as_ref()),
            (Some(mask), self.filter.as_deref()),
            &mut scene.meshes,
            self.view.culling_camera,
            stats,
        )
    }

    fn visible_rows(
        &self,
        scene: &mut SceneGpu,
        instances: Option<&Arc<InstanceSet>>,
        frame: &Frame<'_>,
        native: Option<&Arc<SceneVisibility>>,
        frustum_resolved: bool,
    ) -> Masks {
        let geometry = frame.geometry;
        let model = frame.source.model;
        let extensions = frame.extensions.as_ref();
        let count = self.objects.map_or(0, |rows| rows.len());
        let camera = self.view.culling_camera;
        let culled = geometry
            .zip(instances)
            .filter(|_| !frustum_resolved && camera.frustum_culling(self.node))
            .map(|(g, set)| {
                scene
                    .instances
                    .visibility(g, set, camera, self.filter.as_ref())
            })
            .or_else(|| self.filter.clone());
        let mesh_draws = extensions.map_or_else(Vec::new, |e| {
            e.mesh_draws(
                model.map(Arc::as_ref).zip(geometry.map(Arc::as_ref)),
                culled.as_ref(),
            )
        });
        let culled = match (culled, native) {
            (Some(mask), Some(native)) => Some(SceneVisibility::intersect(&mask, native)),
            (mask, native) => mask.or_else(|| native.cloned()),
        };
        let prepared = (!mesh_draws.is_empty()).then(|| {
            let mut prepared = culled
                .clone()
                .unwrap_or_else(|| Arc::new(SceneVisibility::all(count)));
            for draw in &mesh_draws {
                prepared = SceneVisibility::union(&prepared, &draw.visibility);
            }
            prepared
        });
        Masks {
            culled,
            prepared,
            all: SceneVisibility::all(count),
            mesh_draws,
        }
    }
}

pub(super) struct Masks {
    pub culled: Option<Arc<SceneVisibility>>,
    pub mesh_draws: Vec<extensions::ExtensionMeshDraw>,
    prepared: Option<Arc<SceneVisibility>>,
    all: SceneVisibility,
}

pub(super) struct PlanInputs<'a> {
    pub batch_view: Option<instances::BatchView>,
    pub node: &'a Node,
    pub instances: Option<&'a Arc<InstanceSet>>,
    pub objects: Option<&'a Arc<[SceneObject]>>,
    pub probe_slots: &'a Option<Arc<[u8]>>,
    pub partition: bool,
    pub depthless: bool,
    pub weighted_meshes: bool,
    pub renderables: CaptureRenderables,
    pub effects: ScreenSettings,
    pub diagnostic: MaterialDebug,
    pub lights: &'a LightSet,
    pub environment: Option<&'a EnvironmentInput<'a>>,
    pub has_material_probes: bool,
}

pub(super) struct DrawPlans<'a> {
    pub color: Option<Arc<ColorPlan>>,
    pub depth: Option<Arc<ColorPlan>>,
    pub ao: Option<OcclusionSettings>,
    pub replays: Vec<(&'a extensions::ExtensionMeshDraw, Option<Arc<ColorPlan>>)>,
}

impl Masks {
    pub(super) fn visible(&self) -> &SceneVisibility {
        self.culled.as_deref().unwrap_or(&self.all)
    }

    pub(super) fn prepared(&self) -> &SceneVisibility {
        self.prepared.as_deref().unwrap_or_else(|| self.visible())
    }

    pub(super) fn plan(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        scene: &mut SceneGpu,
        stats: &mut SceneDrawStats,
        gpu_plan: Option<Arc<ColorPlan>>,
        input: PlanInputs<'_>,
    ) -> DrawPlans<'_> {
        let PlanInputs {
            batch_view,
            node,
            instances,
            objects,
            probe_slots,
            partition,
            depthless,
            weighted_meshes,
            renderables,
            effects,
            diagnostic,
            lights,
            environment,
            has_material_probes,
        } = input;
        let visibility = self.visible();
        let culled = self.culled.as_ref();
        let full_visibility = (culled.is_none() && (partition || batch_view.is_some()))
            .then(|| Arc::new(SceneVisibility::all(objects.map_or(0, |o| o.len()))));
        let mesh_draws = &self.mesh_draws;
        let mut color_plan_for = |slots, lightmaps| {
            instances
                .zip(culled.or(full_visibility.as_ref()))
                .zip(objects)
                .and_then(|((set, visibility), objects)| {
                    scene.instances.color_plan(
                        (ctx.device, queue, &mut *ctx.encoder, &mut scene.uploads),
                        set,
                        visibility,
                        objects,
                        (weighted_meshes, true, batch_view),
                        (slots, lightmaps),
                    )
                })
        };
        let color_plan = gpu_plan.or_else(|| {
            (!depthless)
                .then(|| color_plan_for(probe_slots.clone(), true))
                .flatten()
        });
        let ao = OcclusionSettings::from_node(node).filter(|_| {
            if depthless
                || !renderables.includes(false)
                || effects
                    .indirect
                    .is_some_and(|settings| settings.occlusion > 0.0)
            {
                return false;
            }
            (diagnostic == MaterialDebug::AmbientOcclusion
                || lights.has_ambient()
                || environment.is_some_and(EnvironmentInput::contributes_light)
                || has_material_probes && EnvironmentInput::probe_controls(node).0 > 0.0
                || probe_slots.is_some())
                && instances
                    .as_ref()
                    .zip(objects)
                    .is_some_and(|(set, objects)| {
                        set.color_draws(color_plan.as_deref(), visibility)
                            .any(|draw| receives_occlusion(&objects[draw.source as usize].mesh))
                    })
        });
        let depth_plan = if ao.is_some() && (partition) {
            color_plan_for(None, false)
        } else {
            color_plan.clone()
        };
        let mesh_replays: Vec<_> = mesh_draws
            .iter()
            .map(|draw| {
                let plan = instances.zip(objects).and_then(|(set, objects)| {
                    scene.instances.color_plan(
                        (ctx.device, queue, &mut *ctx.encoder, &mut scene.uploads),
                        set,
                        &draw.visibility,
                        objects,
                        (false, false, None),
                        (probe_slots.clone(), true),
                    )
                });
                (draw, plan)
            })
            .collect();
        stats.color_compaction_uploads = scene.instances.color_uploads;
        scene.instances.record_transfer_stats(stats);
        DrawPlans {
            color: color_plan,
            depth: depth_plan,
            ao,
            replays: mesh_replays,
        }
    }
}

pub(super) struct Eligibility {
    pub count: usize,
    pub native: Option<Arc<SceneVisibility>>,
    replay: Option<Arc<SceneVisibility>>,
    has_mesh_draws: bool,
    pub gpu_allowed: bool,
}

impl Eligibility {
    pub(super) fn resolve(
        source: &setup::Source<'_>,
        geometry: Option<&SceneGeometry>,
        extension: Option<&mut PreparedExtensions<'_>>,
        eligibility: Option<Arc<SceneVisibility>>,
        total: usize,
    ) -> Self {
        let has_mesh_draws = extension.as_ref().is_some_and(|e| e.has_mesh_draws());
        // Both streams share the original camera query. A takeover narrows
        // only the native draws, not the extension's mesh replays.
        let replay = if has_mesh_draws {
            eligibility.clone()
        } else {
            None
        };
        let native = if let Some(extension) = extension {
            extension.apply_takeovers(source.model.map(Arc::as_ref).zip(geometry), eligibility)
        } else {
            eligibility
        };
        let count = native.as_ref().map_or(total, |mask| mask.visible_count());
        Self {
            native,
            replay,
            count,
            has_mesh_draws,
            gpu_allowed: false,
        }
    }

    pub(super) fn culling<'a>(
        &'a self,
        view: &'a View<'a>,
        source: &setup::Source<'a>,
        objects: Option<&'a Arc<[SceneObject]>>,
    ) -> Culling<'a> {
        Culling {
            view,
            objects,
            node: source.node,
            filter: if self.has_mesh_draws {
                &self.replay
            } else {
                &self.native
            },
            gpu_allowed: self.gpu_allowed,
        }
    }
}

pub(super) struct Selection {
    pub selected: bool,
    pub instances: Option<Arc<InstanceSet>>,
    pub gpu_plan: Option<Arc<ColorPlan>>,
    pub masks: Masks,
}

impl Culling<'_> {
    pub(super) fn select(
        &self,
        scene: &mut SceneGpu,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        stats: &mut SceneDrawStats,
        frame: &Frame<'_>,
    ) -> Selection {
        let node = self.node;
        let model = frame.source.model;
        let eligibility = &frame.eligibility;
        if let Some(draw) = frame.table_draw {
            return Selection {
                selected: draw.selected,
                instances: Some(draw.set.clone()),
                gpu_plan: Some(draw.plan.clone()),
                masks: self.visible_rows(scene, Some(&draw.set), frame, None, true),
            };
        }
        let selected = frame.source.selection();
        let previous_bytes = scene.instances.uploaded_bytes();
        let instances = self
            .objects
            .filter(|_| eligibility.count != 0 || eligibility.has_mesh_draws)
            .map(|objects| {
                scene.instances.get_projected(
                    (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                    objects,
                    frame.geometry,
                    &selected,
                    node.children
                        .iter()
                        .find_map(|group| group.translation_sample.as_deref()),
                )
            });
        xrack_runtime::update_profile::upload(
            "instance-upload",
            node.element_id().unwrap_or("<unnamed>"),
            scene
                .instances
                .uploaded_bytes()
                .saturating_sub(previous_bytes) as usize,
        );
        let keep_casters = node.boolean("shadows", false);
        scene.instances.retain_shadow_rows(keep_casters);
        let sparse = if !keep_casters
            && self.filter.is_none()
            && self.gpu_culling()
            && let Some((geometry, set)) = frame.geometry.zip(instances.as_ref())
        {
            scene.instances.sparse_plan(
                (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                geometry,
                set,
                &mut scene.meshes,
                self.view.culling_camera,
            )
        } else {
            None
        };
        let sparse = sparse.or_else(|| {
            if keep_casters
                || !self.gpu_culling()
                || self.filter.is_some()
                || self.node.boolean("depth-prepass", false)
                || self.node.boolean("ambient-occlusion", false)
                || self.view.stencil.is_some()
                || self.view.pipeline != CapturePipelineState::default()
                || self.view.region != CaptureRegion::Full
                || self.view.inline_origin.is_some()
                || !self
                    .view
                    .culling_camera
                    .same_frustum(self.view.raster_camera)
                || frame.extensions.is_some()
                || frame.source.color_pass.is_some()
            {
                return None;
            }
            let set = instances.as_ref()?;
            let plan = scene.instances.material_plan(
                (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                set,
                (self.objects?, None),
                &mut scene.meshes,
                (self.view.culling_camera, self.view.raster_size),
                stats,
            )?;
            Some(plan)
        });
        let covered = sparse.is_none() && self.fully_inside(scene, ctx, queue, instances.as_ref());
        let gpu_plan = sparse.or_else(|| {
            if covered {
                None
            } else {
                self.frustum(scene, ctx, queue, stats, instances.as_ref())
            }
        });
        if gpu_plan.is_some()
            && self.filter.is_none()
            && self.gpu_culling()
            && frame.extensions.is_none()
            && frame.source.color_pass.is_none()
            && self
                .view
                .culling_camera
                .same_frustum(self.view.raster_camera)
            && let Some(set) = instances.as_ref()
            && let Some(layout) = model.and_then(|m| m.table_projection())
            && let Some(geometry) = frame.geometry
        {
            scene
                .instances
                .remember_tables(layout, geometry, set, stats);
        }
        let masks = self.visible_rows(
            scene,
            instances.as_ref(),
            frame,
            eligibility
                .native
                .as_ref()
                .filter(|_| eligibility.has_mesh_draws),
            covered || gpu_plan.is_some(),
        );

        Selection {
            selected: !selected.is_empty(),
            instances,
            gpu_plan,
            masks,
        }
    }
}

/// A draw list borrows the visibility masks that keep its replay rows alive.
/// Occlusion, color and motion all use these same ranges.
pub(super) struct Batches<'a> {
    pub masks: &'a Masks,
    pub instances: Option<&'a Arc<InstanceSet>>,
    pub shader_constants: &'a CaptureShaderConstants,
    pub probe_slots: Option<Arc<[u8]>>,
    pub plans: DrawPlans<'a>,
}

impl<'a> Batches<'a> {
    pub(super) fn prepare(
        rows: Rows<'a>,
        frame: &Frame<'_>,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        scene: &mut SceneGpu,
        stats: &mut SceneDrawStats,
        input: BatchPlan<'_>,
    ) -> Self {
        let source = frame.source;
        let view = &frame.view;
        let surroundings = &frame.surroundings;
        let probes = surroundings.probes.as_ref();
        let eligibility = &frame.eligibility;
        let objects = frame.objects();
        let masks = rows.masks;
        let instances = rows.instances;
        let mesh_draws = &masks.mesh_draws;
        let culled = &masks.culled;
        let weighted_meshes = input.surface.blend.weighted_meshes;
        let capturing = input.surface.transmission.is_some();
        let gpu_plan = input.gpu_plan;
        let camera = view.camera;
        let has_geometry = eligibility.count != 0;
        stats.culled_instances = stats
            .culled_instances
            .saturating_add((eligibility.count - masks.visible().visible_count()) as u64);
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
                ctx,
                queue,
                stats,
                instances,
                culled.as_ref()?,
            )
        });

        #[cfg(all(xrg_experiment, xrg_live))]
        input.trace.mark("setup");
        let plans = masks.plan(
            ctx,
            queue,
            scene,
            stats,
            gpu_plan,
            visibility::PlanInputs {
                batch_view: if !partition
                    && !capturing
                    && !weighted_meshes
                    && !view.depthless
                    && view.stencil.is_none()
                    && view.raster == RasterMode::Fill
                    && !view.region.maps_viewport()
                    && frame.extensions.is_none()
                    && instances.is_some_and(|set| set.can_group_opaque())
                    && instances::batch_materials()
                {
                    instances::BatchView::new(view.raster_camera, view.raster_size)
                } else {
                    None
                },
                node: source.node,
                instances,
                objects,
                probe_slots: &probe_slots,
                partition,
                depthless: view.depthless,
                weighted_meshes,
                renderables: view.renderables,
                effects: input.surface.effects,
                diagnostic: source.diagnostic,
                lights: input.lights,
                environment: surroundings.environment.as_ref(),
                has_material_probes: surroundings.has_material_probes,
            },
        );

        Self {
            masks,
            instances,
            shader_constants: rows.shader_constants,
            probe_slots,
            plans,
        }
    }

    pub(super) fn draws<'b>(
        &'b self,
        frame: &Frame<'b>,
        geometry: GeometryBindings<'b>,
        size: [u32; 2],
    ) -> Option<MeshColorDraws<'b>> {
        Some(MeshColorDraws {
            triangles: None,
            set: self.instances?.as_ref(),
            objects: frame.objects()?,
            visibility: self.masks.visible(),
            geometry,
            plan: self.plans.color.as_deref(),
            region: frame.view.region,
            inline_rect: frame.view.inline_origin.map(|origin| (origin, size)),
            point_extent: frame.view.raster_size,
            material_override: None,
        })
    }
}

pub(super) struct BatchPlan<'a> {
    pub surface: &'a surfaces::SurfacePlan,
    pub gpu_plan: Option<Arc<ColorPlan>>,
    pub lights: &'a LightSet,
    #[cfg(all(xrg_experiment, xrg_live))]
    pub trace: &'a mut xrg_frame::Stages,
}

pub(super) struct Rows<'a> {
    pub masks: &'a Masks,
    pub instances: Option<&'a Arc<InstanceSet>>,
    pub shader_constants: &'a CaptureShaderConstants,
}
