//! Turn camera and material visibility into a concrete output format and set of
//! surfaces. No color attachment is opened until these choices are final.
use super::*;

pub(super) struct Inputs<'a> {
    pub stats: &'a mut SceneDrawStats,
    pub items: &'a Arc<ItemTextureViews>,
    pub shader_constants: &'a CaptureShaderConstants,
    pub indirect: bool,
    #[cfg(target_os = "macos")]
    pub initial_indices_prepared: &'a mut bool,
    pub support: surfaces::Support<'a>,
    pub opaque: &'a mut OpaqueDepth,
}

pub(super) struct Prepared<'a> {
    pub masks: visibility::Masks,
    pub instances: Option<Arc<InstanceSet>>,
    pub gpu_plan: Option<Arc<ColorPlan>>,
    pub augment_textures: Option<bindings::Augment>,
    pub surface: surfaces::SurfacePlan,
    pub illumination: surfaces::Illumination,
    pub output: ColorOutput<'a>,
}

impl<'a> Frame<'a> {
    pub(super) fn prepare(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        scene: &mut SceneGpu,
        inputs: Inputs<'_>,
    ) -> Prepared<'a> {
        let source = self.source;
        let node = source.node;
        let view = &self.view;
        let model = source.model;
        let objects = self.objects();
        let lod_fade = self.geometry.is_some_and(|g| g.lod_fade);
        let extensions = &self.extensions;
        let known_inputs = extensions.as_ref().is_none_or(|e| e.managed_world());
        let augment_textures = bindings::Augment::configure(
            scene,
            ctx.device,
            queue,
            source.target,
            inputs.items,
            inputs.shader_constants,
            source.color_pass.and_then(|c| c.augment),
        );
        let raster = view.raster;
        let probes = self.surroundings.probes.as_ref();
        self.eligibility.gpu_allowed = inputs.indirect
            && !lod_fade
            && raster == RasterMode::Fill
            && probes.is_none()
            && known_inputs
            && !view.offscreen
            && !view.depthless;
        let culling = self.eligibility.culling(view, source, objects);
        let visibility::Selection {
            selected,
            instances,
            gpu_plan,
            masks,
        } = culling.select(scene, ctx, queue, inputs.stats, self);
        let prepared_visibility = masks.prepared();
        #[cfg(target_os = "macos")]
        if !*inputs.initial_indices_prepared
            && !view.offscreen
            && SceneUploads::supported(ctx.device)
            && let Some(objects) = objects
            && prepared_visibility.visible_count() != 0
        {
            *inputs.initial_indices_prepared = true;
            prepare_draw_indices(
                prepared_visibility
                    .runs(0..objects.len() as u32)
                    .flatten()
                    .map(|index| &objects[index as usize].mesh),
            );
        }

        let visible = surfaces::Visible {
            source,
            view,
            instances: instances.as_deref(),
            objects,
            visibility: masks.visible(),
            prepared_visibility,
            mesh_draws: &masks.mesh_draws,
            particles: source
                .captured_particles()
                .map(|p| p.draw)
                .or(self.particle_draw),
            extensions: extensions.as_ref(),
            composite: self.composite,
        };
        let surface = visible.plan(
            ctx,
            inputs.support,
            inputs.opaque,
            &mut self.plan,
            inputs.stats,
            raster,
        );
        let illumination = surfaces::Illumination::new(
            node,
            view,
            model.map(Arc::as_ref),
            self.selection,
            self.surroundings.rgb,
            !self.surroundings.fog_volumes.is_empty(),
        );
        #[cfg(target_os = "macos")]
        illumination.precompile(
            &mut scene.pipelines,
            ctx.device,
            &visible,
            self.eligibility.count != 0,
            self.surroundings.environment.is_some()
                || probes.is_some()
                || self.surroundings.has_material_probes,
            surface.effects.active()
                || surface.blend.weighted
                || lod_fade
                || raster != RasterMode::Fill,
        );
        let output = illumination.output(
            source,
            view,
            ctx.format,
            &self.plan.post,
            &self.surroundings.fog_volumes,
            surfaces::GeometryStyle {
                selected,
                lod_fade,
                sample_count: surface.samples.count,
                raster,
            },
        );

        Prepared {
            masks,
            instances,
            gpu_plan,
            augment_textures,
            surface,
            illumination,
            output,
        }
    }
}
