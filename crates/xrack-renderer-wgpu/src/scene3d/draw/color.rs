use super::*;

impl Blending {
    pub(super) fn plan(visible: &surfaces::Visible<'_>, oit_method: Option<&str>) -> Self {
        let surfaces::Visible {
            view,
            source,
            particles,
            instances,
            visibility,
            extensions,
            ..
        } = *visible;
        let world_alpha = extensions.is_some_and(|e| e.has_world_alpha());
        let node = source.node;
        let reflection = source.reflection();
        let renderables = view.renderables;

        let pipeline_state = view.pipeline;
        let depthless = view.depthless;
        let has_custom_blend = particles.is_some_and(ParticleDraw::has_custom_blend);
        let visible_transparency = renderables.includes(true)
            && instances.is_some_and(|set| set.has_visible_transparency(visibility));
        let ordered_material = renderables.includes(true)
            && instances.is_some_and(|set| set.requires_sorted_transparency(visibility));
        let force_direct = depthless
            || oit_method == Some("sorted")
            || pipeline_state.blend.is_some()
            || pipeline_state.depth_write == Some(true)
            || pipeline_state.color_write_mask != 15;
        let model_transparency = renderables.includes(true)
            && particles.is_some_and(ParticleDraw::has_model_transparency);
        let wants_weighted = oit_method.map_or_else(
            || node.boolean("order-independent-transparency", false),
            |mode| matches!(mode, "weighted" | "linked-list"),
        );
        let weighted = !force_direct
            && (world_alpha
                || model_transparency
                || (wants_weighted
                    && (!ordered_material && visible_transparency
                        || (reflection || !ordered_material)
                            && particles.is_some_and(ParticleDraw::has_source_over))));
        let direct_models = force_direct && model_transparency;
        let weighted_meshes = weighted && !ordered_material;
        let sorted_meshes = !depthless && visible_transparency && !weighted_meshes;
        Self {
            has_custom_blend,
            ordered_material,
            visible_transparency,
            world_alpha,
            weighted,
            weighted_meshes,
            sorted_meshes,
            direct_models,
        }
    }
}

impl Sprites<'_> {
    pub(super) fn draw(
        &self,
        pipelines: &mut ParticlePipelines,
        device: &wgpu::Device,
        pass: &mut RecordedRenderPass<'_>,
        accumulation: bool,
        scene_depth: Option<&ParticleDepth>,
    ) {
        let Some(view) = self.view else {
            return;
        };
        let batches = if accumulation {
            &self.batches.weighted
        } else {
            &self.batches.direct
        };
        let linked = self
            .linked
            .filter(|_| accumulation)
            .map(|frame| (frame, self.depth));
        pipelines.draw(
            device,
            pass,
            batches,
            self.output,
            (accumulation, linked),
            (
                view,
                self.batches.affectors.as_ref(),
                scene_depth,
                self.section,
                None,
            ),
        );
    }
}

impl ColorPasses<'_> {
    pub(super) fn bind(&self, pass: &mut RecordedRenderPass<'_>, globals: &wgpu::BindGroup) {
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(2, self.environment, &[]);
    }

    pub(super) fn models(
        &self,
        gpu: &mut MeshEncoder<'_>,
        pass: &mut RecordedRenderPass<'_>,
        output: ColorOutput<'_>,
    ) {
        draw_model_particles(
            self.global_reflections,
            (&self.sprites.batches.models, self.zero_data),
            (gpu.meshes, gpu.pipelines),
            (gpu.device, gpu.queue),
            pass,
            gpu.stats,
            output,
        );
    }

    pub(super) fn direct_models(
        &self,
        gpu: &mut MeshEncoder<'_>,
        pass: &mut RecordedRenderPass<'_>,
        globals: &wgpu::BindGroup,
    ) {
        if self.blend.direct_models {
            self.bind(pass, globals);
            self.models(
                gpu,
                pass,
                ColorOutput {
                    pass: ColorPass::Transparent,
                    ..self.output
                },
            );
        }
    }
}
