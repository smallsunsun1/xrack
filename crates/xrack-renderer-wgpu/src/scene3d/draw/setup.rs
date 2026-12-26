//! Resolve the destination once. Capture extensions can supply meshes before
//! viewport culling. Inline views reuse their caller's geometry and attachments.
use super::*;
use xrack_runtime::scene3d::SceneModel;

pub(super) struct Source<'a> {
    pub target: &'a DrawTarget<'a>,
    pub node: &'a Node,
    pub camera: Option<SceneCamera>,
    pub viewport: Option<&'a target::Viewport<'a>>,
    pub color_pass: Option<&'a target::ColorCapture<'a>>,
    pub model: Option<&'a Arc<SceneModel>>,
    pub models: &'a CaptureModels,
    pub source_filter: CaptureRenderables,
    pub history: CaptureLoads,
    pub multisample: Option<CaptureMultisample<'a>>,
    pub depth: target::DepthPlan<'a>,
    pub area: target::RasterArea,
    pub pipeline: CapturePipelineState,
    pub diagnostic: MaterialDebug,
    pub ground_grid: Option<grid::GridSettings>,
    pub shadow_debug: shadow_debug::Settings,
    pub blend_constant: Option<wgpu::Color>,
    viewport_extensions: extensions::ViewExtensions,
}

impl<'a> Source<'a> {
    pub(super) fn new(
        target: &'a DrawTarget<'a>,
        node: &'a Node,
        camera: Option<SceneCamera>,
        ctx: &mut GpuPaintContext<'_>,
        reload: &mut multisampling::ColorReload,
        all_models: &'a CaptureModels,
    ) -> Self {
        let viewport = target.viewport();
        let color_pass = target.color_capture();
        let offscreen = viewport.is_none();
        let capture_multisample = color_pass.and_then(|c| c.multisample);
        if let Some(capture) = capture_multisample
            && capture.reload.replace(false)
        {
            reload.record(
                ctx.device,
                ctx.encoder,
                ctx.target,
                capture.color,
                capture.samples,
            );
        }
        let depth = target::DepthPlan::new(target, node, camera);
        let mut pipeline_state =
            color_pass.map_or_else(CapturePipelineState::default, |c| c.pipeline_state);
        if depth.disabled {
            pipeline_state.depth_compare = Some(CaptureDepthCompare::Always);
            pipeline_state.depth_write = Some(false);
        }
        let viewport_extensions = if viewport.is_some_and(|v| v.inline.is_none()) {
            extensions::ViewExtensions::for_names(node.strings("render-extensions"))
        } else {
            Default::default()
        };
        let area = target.raster_area(node, camera, ctx);
        let attachment_blends = color_pass.and_then(|c| c.attachment_blends);
        if !offscreen {
            pipeline_state.wireframe = node.boolean("debug-wireframe", false);
        }
        let diagnostic = if offscreen {
            MaterialDebug::None
        } else {
            MaterialDebug::from_node(node)
        };
        let debug_material = diagnostic.active();
        let ground_grid = if offscreen || debug_material {
            None
        } else {
            grid::GridSettings::from_node(node)
        };
        let shadow_debug = if offscreen {
            Default::default()
        } else {
            shadow_debug::Settings::from_node(node)
        };
        let blend_constant = pipeline_state
            .blend_constant
            .or_else(|| {
                attachment_blends
                    .is_some_and(|blends| blends.iter().any(|blend| blend.uses_constant()))
                    .then_some(Color(0))
            })
            .map(gpu_blend_constant);
        let model = match node.properties.get("model") {
            Some(Value::SceneObjects(model)) => Some(model),
            _ => None,
        };
        Self {
            target,
            node,
            camera,
            viewport,
            color_pass,
            model,
            models: color_pass.map_or(all_models, |c| c.models),
            source_filter: color_pass.map_or(CaptureRenderables::All, |c| c.renderables),
            history: color_pass.map_or_else(CaptureLoads::default, |c| c.loads),
            multisample: capture_multisample,
            depth,
            area,
            pipeline: pipeline_state,
            diagnostic,
            ground_grid,
            shadow_debug,
            blend_constant,
            viewport_extensions,
        }
    }

    pub(super) fn selection(&self) -> InstanceSelection {
        InstanceSelection {
            id: self
                .node
                .text("selected-object")
                .unwrap_or_default()
                .to_owned(),
            rows: self.model.map_or_else(Vec::new, |model| {
                model.resolve_nodes(self.node.strings("selected-nodes"))
            }),
        }
    }

    pub(super) fn reflection(&self) -> bool {
        matches!(self.target.output, Destination::Reflection { .. })
    }

    pub(super) fn sample(&self) -> Option<&'a AaSample> {
        self.viewport.and_then(|v| v.sample)
    }

    pub(super) fn owner(&self) -> Option<effect_history::Owner<'a>> {
        self.viewport.map(|v| v.owner)
    }

    pub(super) fn keep_samples(&self) -> bool {
        self.multisample.is_some_and(|m| m.keep_samples)
    }

    pub(super) fn inline_origin(&self) -> Option<[u32; 2]> {
        self.viewport.and_then(|v| v.inline).map(|v| v.origin)
    }

    pub(super) fn load_shared(&self) -> bool {
        self.depth.shared.is_some_and(|s| s.load)
    }

    pub(super) fn load_color(&self) -> bool {
        self.load_shared() || self.history.color
    }

    pub(super) fn named_geometry(&self) -> Option<NamedGeometry<'a>> {
        self.color_pass.and_then(|c| c.geometry)
    }

    pub(super) fn attachment_blends(
        &self,
    ) -> Option<&'a Arc<[xrack_runtime::scene_effect::CaptureAttachmentBlend]>> {
        self.color_pass.and_then(|c| c.attachment_blends)
    }

    pub(super) fn captured_particles(&self) -> Option<ReflectionParticles<'a>> {
        match &self.target.output {
            Destination::Reflection { particles, .. } => *particles,
            _ => None,
        }
    }

    pub(super) fn composite<'b>(
        &'b self,
        items: Option<&'b ItemTextureViews>,
    ) -> Option<CompositeInput<'b>> {
        if let Some(items) = items {
            self.camera
                .filter(|_| !self.area.region.is_empty())
                .and_then(|camera| {
                    CompositeInput::from_node(self.node, camera, self.target.captures, items)
                })
        } else {
            self.color_pass.and_then(|c| c.composite)
        }
    }

    pub(super) fn extensions(&self) -> &extensions::ViewExtensions {
        self.color_pass
            .and_then(|c| c.extension)
            .map_or(&self.viewport_extensions, |e| e.extensions)
    }

    pub(super) fn begin_capture(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        transient: &mut crate::transient_textures::TransientTextures,
        world: &world::budget::Pool,
    ) -> Option<PreparedExtensions<'a>> {
        let extension = self.color_pass?.extension?;
        let camera = self.camera?;
        let region = self.area.region;
        self.extensions().begin(
            (
                extension.owner.id,
                extension.owner.capture,
                extension.revision,
            ),
            (region.camera(camera), camera, ctx.size, region),
            ctx,
            queue,
            (
                extension.redraw,
                Some(self.target.captures),
                self.model.map(Arc::as_ref),
                transient,
                world,
                false,
                false,
                false,
            ),
        )
    }

    pub(super) fn renderables(&self) -> CaptureRenderables {
        if !self.source_filter.includes_3d()
            || self
                .color_pass
                .is_none_or(|c| c.override_material.is_none())
        {
            self.source_filter
        } else if self.named_geometry().is_some() {
            CaptureRenderables::Opaque
        } else {
            CaptureRenderables::All
        }
    }

    pub(super) fn geometry(
        &self,
        capture_mesh_draws: bool,
    ) -> (Option<Arc<SceneGeometry>>, Option<Arc<SceneGeometry>>) {
        let inline = self.viewport.and_then(|v| v.inline);
        let override_material = self.color_pass.and_then(|c| c.override_material);
        let region = self.area.region;
        let Self {
            model,
            camera,
            node,
            source_filter,
            models,
            ..
        } = *self;
        let geometry = if region.is_empty() {
            None
        } else if let Some(viewport) = inline {
            Some(viewport.geometry.clone())
        } else {
            model
                .filter(|_| source_filter.includes_3d() || capture_mesh_draws)
                .zip(camera.as_ref())
                .map(|(model, camera)| {
                    let geometry = model.render_geometry(
                        camera,
                        xrack_runtime::scene3d::SceneLodFade::from_node(node),
                    );
                    let material = source_filter
                        .includes_3d()
                        .then_some(override_material)
                        .flatten();
                    geometry
                        .for_capture(model, camera.layer_mask(), source_filter, material, models)
                        .with_section_caps(camera, source_filter)
                })
        };
        let lod_geometry = model
            .filter(|model| !region.is_empty() && geometry.is_none() && model.has_subtree_lods())
            .zip(camera.as_ref())
            .map(|(model, camera)| {
                model.render_geometry(
                    camera,
                    xrack_runtime::scene3d::SceneLodFade::from_node(node),
                )
            });
        (geometry, lod_geometry)
    }

    pub(super) fn sample_particles(
        &self,
        selection: Option<&SceneGeometry>,
        collector: &mut viewport_statistics::ViewportCollector,
    ) -> (Option<ParticleDraw<'a>>, Option<std::time::Duration>) {
        let Self {
            camera,
            models,
            node,
            source_filter,
            ..
        } = *self;
        let region = self.area.region;
        let offscreen = self.viewport.is_none();
        let reflection = self.reflection();
        let override_material = self.color_pass.and_then(|c| c.override_material);
        let particle_sample_start = (!offscreen
            && collector
                .particles
                .as_ref()
                .is_some_and(|stats| stats.budget != 0))
        .then(std::time::Instant::now);
        let particle_draw = camera
            .as_ref()
            .filter(|_| !reflection && !region.is_empty() && models.includes_particles())
            .and_then(|camera| {
                if offscreen {
                    ParticleDraw::sample_with_capture_material(
                        node,
                        camera,
                        selection,
                        source_filter,
                        override_material,
                    )
                } else {
                    let work = collector
                        .particles
                        .as_mut()
                        .map(|stats| stats.emitters.as_mut_slice())
                        .unwrap_or_default();
                    ParticleDraw::sample_viewport(node, camera, selection, work)
                }
            });
        let particle_sampling = particle_sample_start
            .zip(particle_draw.as_ref())
            .map(|(start, _)| start.elapsed());
        (particle_draw, particle_sampling)
    }
}

impl<'a> Source<'a> {
    pub(super) fn culling_camera(
        &self,
        camera: SceneCamera,
        plan: &presentation::Plan<'_>,
    ) -> ([f32; 2], SceneCamera) {
        let sample = self.sample();
        let raster_size = plan.size;
        let reconstruction = &plan.reconstruction;
        let clip_offset = if let Some(plan) = reconstruction {
            [
                2. * plan.offset[0] / raster_size[0] as f32,
                -2. * plan.offset[1] / raster_size[1] as f32,
            ]
        } else {
            sample.map_or([0.; 2], |sample| sample.clip_offset(raster_size))
        };
        let culling_camera = if reconstruction.is_some() || sample.is_some() {
            camera.with_clip_offset(clip_offset)
        } else {
            camera
        };

        (clip_offset, culling_camera)
    }

    pub(super) fn begin_view(
        &self,
        view: &View<'_>,
        capture_extensions: Option<PreparedExtensions<'a>>,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        transient: &mut crate::transient_textures::TransientTextures,
        world: &world::budget::Pool,
    ) -> Option<PreparedExtensions<'a>> {
        let Some(redraw) = self.viewport.and_then(|v| v.extension_redraw) else {
            return capture_extensions;
        };
        let node = self.node;
        let camera = *view.camera;
        self.extensions().begin(
            (
                node.element_id(),
                None,
                node.int("render-extension-revision").unwrap_or(0),
            ),
            (*view.raster_camera, camera, view.raster_size, view.region),
            ctx,
            queue,
            (
                redraw,
                Some(self.target.captures),
                self.model.map(Arc::as_ref),
                transient,
                world,
                !node.boolean("multisampling", false),
                node.boolean("shadows", false) && camera.sections().is_empty(),
                !view.depthless && node.text("oit-method") != Some("sorted"),
            ),
        )
    }
}

impl<'a> Frame<'a> {
    pub(super) fn objects(&self) -> Option<&'a Arc<[SceneObject]>> {
        self.geometry
            .map(|g| g.objects())
            .filter(|objects| !objects.is_empty())
    }
}
