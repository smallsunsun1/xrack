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
        depth: &mut depth::MaterialDepth<'_>,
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

        // Share the normal, base-color and emission capture with custom
        // effects. The mesh pipeline evaluates UV transforms, alpha tests,
        // normal maps, authored WGSL and deformed vertices in a single pass.
        let material = ray_surface && ray::needs_material();
        let surface = postprocess.effects.prepare_surface(
            ctx.device,
            surface_size,
            raster_camera,
            material,
        )?;
        let mut pass = if let Some([base, emissive]) = &surface.material {
            let clear = wgpu::LoadOp::Clear(raster_camera.depth_clear());
            // Use only the established conservative opaque depth path. It
            // biases the seed away from the camera, preserving strict depth
            // tests, cutouts, equal-depth order and the primary MSAA surface.
            let load = if surface_size == raster_size
                && scissor.is_none()
                && depth.can_seed_capture()
                && self.draws.is_some()
            {
                depth.record(
                    ctx,
                    gpu,
                    self.draws,
                    depth::Stage::Capture(clear),
                    &surface.depth.view,
                );
                wgpu::LoadOp::Load
            } else {
                clear
            };
            let colors = [&surface.view, base, emissive].map(|view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })
            });
            crate::viewport_gpu_timing::render_pass(
                ctx.encoder,
                &wgpu::RenderPassDescriptor {
                    label: Some("XRack ray material capture"),
                    color_attachments: &[
                        colors[0].clone(),
                        colors[1].clone(),
                        colors[2].clone(),
                        None,
                    ],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &surface.depth.view,
                        depth_ops: Some(wgpu::Operations {
                            load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                },
            )
        } else {
            viewport_pass(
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
            )
        };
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
            capture_geometry: Some(if material {
                GeometryOutput::Named(
                    (1 << CaptureAttachment::NormalRoughness.index())
                        | (1 << CaptureAttachment::BaseColorMetalness.index())
                        | (1 << CaptureAttachment::EmissiveOcclusion.index()),
                )
            } else {
                GeometryOutput::Surface
            }),
            ..self.output
        };
        gpu.stats.custom_effect_surface_passes += 1;

        self.record_geometry(gpu, &mut pass, capture, false, &[]);
        Some(surface)
    }
}
