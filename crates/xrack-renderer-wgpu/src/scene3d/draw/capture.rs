//! Geometry-only targets share mesh and model-particle submission. A named
//! target ends the current draw. An effect surface feeds the later color pass.
use super::*;
use setup::Source;

pub(super) struct GeometryPass<'a> {
    pub view: &'a View<'a>,
    pub output: ColorOutput<'a>,
    pub draws: Option<&'a MeshColorDraws<'a>>,
    pub globals: &'a wgpu::BindGroup,
    pub environment: &'a wgpu::BindGroup,
    pub reflections: ColorEnvironments<'a>,
    pub global_reflections: ColorEnvironments<'a>,
    pub lightmaps: Option<&'a LightmapBindings<'a>>,
    pub particles: &'a ParticleBatches,
    pub zero_data: &'a wgpu::Buffer,
}

pub(super) struct NamedTarget<'a> {
    pub geometry: NamedGeometry<'a>,
    pub source: &'a Source<'a>,
    pub clear: wgpu::Color,
    pub composite: Option<CompositeInput<'a>>,
    pub depth: &'a wgpu::TextureView,
    pub replays: &'a [(&'a extensions::ExtensionMeshDraw, Option<Arc<ColorPlan>>)],
}

impl GeometryPass<'_> {
    fn record_geometry(
        &self,
        gpu: &mut MeshEncoder<'_>,
        pass: &mut RecordedRenderPass<'_>,
        capture: ColorOutput<'_>,
        combined: bool,
        replays: &[(&extensions::ExtensionMeshDraw, Option<Arc<ColorPlan>>)],
    ) {
        let shading = if combined {
            (self.reflections, self.lightmaps)
        } else {
            (self.global_reflections, None)
        };
        if !replays.is_empty()
            && let Some(draws) = self.draws
        {
            draws.replays(
                (gpu.meshes, gpu.pipelines),
                (gpu.device, gpu.queue),
                pass,
                gpu.stats,
                (capture, replays, self.globals),
                shading,
            );
            pass.set_blend_constant(self.view.blend_constant.unwrap_or(wgpu::Color::TRANSPARENT));
        }
        draw_model_particles(
            self.global_reflections,
            (&self.particles.models, self.zero_data),
            (gpu.meshes, gpu.pipelines),
            (gpu.device, gpu.queue),
            pass,
            gpu.stats,
            capture,
        );
        if let Some(draws) = self.draws {
            draws.batches(
                (gpu.meshes, gpu.pipelines),
                (gpu.device, gpu.queue),
                pass,
                gpu.stats,
                (capture, None),
                shading,
            );
        }
    }

    pub(super) fn named(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        gpu: &mut MeshEncoder<'_>,
        composites: &mut CompositeInputs,
        panels_pass: &mut spatial_capture::PanelDraws,
        target: NamedTarget<'_>,
    ) {
        let NamedTarget {
            geometry: named,
            source,
            clear,
            composite,
            depth,
            replays,
        } = target;
        let view = self.view;
        let panels = view.panels;
        let stencil = view.stencil;
        let discard_depth_stencil = source.depth.discard;
        let capture_multisample = source.multisample;
        let draws_panels = named.combined && !panels.is_empty();
        if discard_depth_stencil {
            record_capture_depth_discard(gpu.stats, stencil);
        }
        let mut pass = named.begin(
            ctx.encoder,
            Some(depth),
            (
                source.depth.clear,
                source.depth.shared,
                source.history,
                draws_panels,
                discard_depth_stencil && !draws_panels,
            ),
            stencil,
            named
                .combined
                .then_some((ctx.target, clear, capture_multisample)),
        );
        let capture = ColorOutput {
            capture_geometry: Some(named.output()),
            named_geometry: true,
            ..self.output
        };
        if let Some(composite) = composite {
            composites.draw(ctx.device, &mut pass, composite, capture, view.clip_offset);
            gpu.stats.scene_capture_composite_draws += 1;
        }
        view.prepare(&mut pass);
        pass.set_bind_group(0, self.globals, &[]);
        pass.set_bind_group(2, self.environment, &[]);
        self.record_geometry(gpu, &mut pass, capture, named.combined, replays);
        drop(pass);
        if draws_panels {
            panels_pass.draw(
                GpuPaintContext {
                    encoder: &mut *ctx.encoder,
                    target: capture_multisample.map_or(ctx.target, |capture| capture.color),
                    ..*ctx
                },
                panels,
                (
                    depth,
                    capture_multisample.map(|_| ctx.target),
                    stencil,
                    capture_store(discard_depth_stencil),
                ),
                *view.raster_camera,
                view.region,
                view.pipeline,
            );
        }
    }

    pub(super) fn effect_surface(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        gpu: &mut MeshEncoder<'_>,
        postprocess: &mut PostProcess,
        post: &PostSettings<'_>,
        ray_surface: bool,
        scissor: Option<[f64; 4]>,
    ) -> Option<EffectSurface> {
        let view = self.view;
        if view.offscreen || !(post.needs_effect_surface() || ray_surface) {
            return None;
        }
        let raster_size = view.raster_size;
        let raster_camera = *view.raster_camera;
        // The post-effect G-buffer already carries world normals and roughness.
        // With no existing consumer, generate just the ray-grid resolution.
        let surface_size = if post.needs_effect_surface() || !ray_surface {
            raster_size
        } else {
            ray::trace_size(raster_size)
        };

        let surface =
            postprocess
                .effects
                .prepare_surface(ctx.device, surface_size, raster_camera)?;
        let mut pass = viewport_pass(
            ctx.encoder,
            &surface.view,
            None,
            Some(&surface.depth.view),
            true,
            (
                Some(wgpu::Color::TRANSPARENT),
                wgpu::LoadOp::Clear(raster_camera.depth_clear()),
                None,
            ),
            false,
        );
        pass.set_bind_group(0, self.globals, &[]);
        pass.set_bind_group(2, self.environment, &[]);
        if surface_size == raster_size {
            view.prepare(&mut pass);
        } else {
            CaptureRegion::scissor(scissor, surface_size).clip(&mut pass);
        }
        let capture = ColorOutput {
            hdr: true,
            sample_count: multisampling::SampleCount::Single,
            capture_geometry: Some(GeometryOutput::Surface),
            ..self.output
        };
        gpu.stats.custom_effect_surface_passes += 1;

        self.record_geometry(gpu, &mut pass, capture, false, &[]);
        Some(surface)
    }
}
