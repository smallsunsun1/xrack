//! Resume color recording only after its inputs are available. Screen lighting,
//! panels and transmission share draw order, but each owns its resolve policy.
use super::*;

impl ColorPasses<'_> {
    /// Blending reads the MSAA attachment directly and resolves it when
    /// finished. Transmission needs its own opaque image before that.
    pub(super) fn resolve_opaque(&self, resume: bool) -> bool {
        let t = &self.targets;
        let blend_pending = resume || (!self.view.panels.is_empty() && t.blend_after_panels);
        t.capturing || (!self.blend.weighted && !blend_pending)
    }

    pub(super) fn capture_depth(
        &self,
        gpu: &mut MeshEncoder<'_>,
        opaque_depth: &mut OpaqueDepth,
        encoder: &mut wgpu::CommandEncoder,
        snapshot: &wgpu::Buffer,
        volume: bool,
    ) {
        let depth = self.targets.depth;
        let sampled_view = self.view.stencil.map(|_| {
            depth.texture().create_view(&wgpu::TextureViewDescriptor {
                label: Some("XRack capture depth aspect"),
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            })
        });
        opaque_depth.capture(
            gpu.device,
            encoder,
            (sampled_view.as_ref().unwrap_or(depth), snapshot),
            self.view.raster_size,
            (self.output.multisampling(), self.view.reverse_depth),
        );
        gpu.stats.opaque_depth_captures += 1;
        gpu.stats.volume_depth_captures += u64::from(volume);
        gpu.stats.particle_depth_captures += u64::from(self.sprites.soft_depth.is_some());
    }

    fn resume<'p>(
        &self,
        encoder: &'p mut wgpu::CommandEncoder,
        stage: CaptureDepthPass,
    ) -> RecordedRenderPass<'p> {
        let targets = &self.targets;
        let discard = targets.discard == Some(stage);
        let after_panels = stage == CaptureDepthPass::BlendingAfterPanels;
        let color = if after_panels {
            targets.opaque
        } else {
            targets.color
        };
        let resolve = !self.blend.weighted || after_panels && targets.capturing;
        let mut pass = viewport_pass(
            encoder,
            targets.multisampled.unwrap_or(color),
            targets.multisampled.filter(|_| resolve).map(|_| color),
            Some(targets.depth),
            !discard && (self.blend.weighted || targets.retain_depth),
            (
                None,
                wgpu::LoadOp::Load,
                self.view.stencil_ops(false, discard),
            ),
            targets.keep_samples || after_panels && self.blend.weighted,
        );
        self.view.prepare(&mut pass);
        pass
    }

    pub(super) fn soft_particles(
        &self,
        gpu: &mut MeshEncoder<'_>,
        encoder: &mut wgpu::CommandEncoder,
        particles: &mut ParticlePipelines,
    ) {
        let mut pass = self.resume(encoder, CaptureDepthPass::SoftParticles);
        self.sprites.draw(
            particles,
            gpu.device,
            &mut pass,
            false,
            self.sprites.soft_depth,
        );
    }

    fn finish_blending(
        &self,
        gpu: &mut MeshEncoder<'_>,
        pass: &mut RecordedRenderPass<'_>,
        globals: &wgpu::BindGroup,
        particles: &mut ParticlePipelines,
    ) {
        if self.blend.sorted_meshes
            && let Some(draws) = self.draws
        {
            draws.sorted_transparency(
                (gpu.meshes, gpu.pipelines),
                (gpu.device, gpu.queue),
                pass,
                gpu.stats,
                self.output,
                self.view.camera,
                self.reflections,
            );
        }
        self.direct_models(gpu, pass, globals);
        self.sprites
            .draw(particles, gpu.device, pass, false, self.sprites.soft_depth);
    }

    pub(super) fn resolve_screen(
        &self,
        gpu: &mut MeshEncoder<'_>,
        encoder: &mut wgpu::CommandEncoder,
        lighting: &mut ScreenLighting,
        surfaces: &OpaqueSurfaces,
        effects: ScreenSettings,
        particles: &mut ParticlePipelines,
    ) -> Result<(), String> {
        let t = &self.targets;
        let panels = !self.view.panels.is_empty();
        let resume = !panels
            && !t.capturing
            && (self.blend.sorted_meshes
                || if self.blend.weighted {
                    self.blend.has_custom_blend
                } else {
                    self.sprites.has_particles
                });
        let destination = if let Some((color, depth_snapshot)) = t.multisampled.zip(t.snapshot) {
            ScreenTarget::Multisampled {
                samples: self.output.sample_count,
                color,
                resolve: self.resolve_opaque(resume).then_some(t.opaque),
                keep_samples: resume || t.continue_opaque || self.blend.weighted || panels,
                depth_snapshot,
            }
        } else {
            ScreenTarget::Single {
                color: t.opaque,
                hdr: self.output.hdr,
            }
        };
        let marker = crate::feature_profile::begin(if effects.indirect.is_some() {
            "screen-gi"
        } else {
            "screen-reflections"
        });
        let [reflected, indirect, bounce] = lighting.resolve(
            (gpu.device, encoder),
            surfaces,
            (destination, t.depth),
            self.view.raster_size,
            (*self.view.raster_camera, effects),
        )?;
        if let Some(m) = marker {
            m.finish(
                if bounce > 0 {
                    "bounce"
                } else {
                    "screen resolve"
                },
                None,
                0,
            );
        }
        gpu.stats.screen_reflection_resolves += u64::from(reflected > 0);
        gpu.stats.screen_reflection_pixels += reflected;
        gpu.stats.screen_indirect_resolves += u64::from(indirect > 0);
        gpu.stats.screen_indirect_pixels += indirect;
        gpu.stats.screen_indirect_bounce_passes += u64::from(bounce > 0);
        gpu.stats.screen_indirect_bounce_pixels += bounce;
        if resume {
            let mut pass = viewport_pass(
                encoder,
                t.multisampled.unwrap_or(t.color),
                t.multisampled
                    .filter(|_| !self.blend.weighted)
                    .map(|_| t.color),
                Some(t.depth),
                self.blend.weighted || t.retain_depth,
                (
                    None,
                    wgpu::LoadOp::Load,
                    self.view.stencil.and_then(|s| s.operations(false)),
                ),
                false,
            );
            self.view.prepare(&mut pass);
            if self.blend.sorted_meshes && self.draws.is_some() {
                self.bind(&mut pass, self.globals);
            }
            self.finish_blending(gpu, &mut pass, self.globals, particles);
        }
        Ok(())
    }

    pub(super) fn draw_panels(
        &self,
        gpu: &mut MeshEncoder<'_>,
        ctx: &mut GpuPaintContext<'_>,
        capture: &mut spatial_capture::PanelDraws,
        particles: &mut ParticlePipelines,
    ) {
        let t = &self.targets;
        let resolve = t
            .multisampled
            .filter(|_| self.resolve_opaque(false))
            .map(|_| t.opaque);
        capture.draw(
            GpuPaintContext {
                encoder: &mut *ctx.encoder,
                target: t.multisampled.unwrap_or(t.opaque),
                size: self.view.raster_size,
                format: self.output.format(),
                ..*ctx
            },
            self.view.panels,
            (
                t.depth,
                resolve,
                self.view.stencil,
                capture_store(t.discard == Some(CaptureDepthPass::Panels)),
            ),
            *self.view.raster_camera,
            self.view.region,
            self.view.pipeline,
        );
        if t.blend_after_panels {
            let mut pass = self.resume(ctx.encoder, CaptureDepthPass::BlendingAfterPanels);
            self.bind(&mut pass, self.globals);
            self.finish_blending(gpu, &mut pass, self.globals, particles);
        }
    }

    pub(super) fn transmit(
        &self,
        gpu: &mut MeshEncoder<'_>,
        ctx: &mut GpuPaintContext<'_>,
        (frame, filter, levels): (
            &transmission::Capture,
            &mut supersampling::Supersampling,
            usize,
        ),
        material: &mut depth::MaterialDepth<'_>,
        globals: &wgpu::BindGroup,
        particles: &mut ParticlePipelines,
    ) {
        let t = &self.targets;
        frame.filter(
            gpu.device,
            ctx.encoder,
            filter,
            levels,
            t.multisampled.is_none().then_some(t.color),
        );
        gpu.stats.transmission_captures += 1;
        gpu.stats.transmission_mip_passes += (levels - 1) as u64;
        material.record(ctx, gpu, self.draws, depth::Stage::Transmission, t.depth);
        if t.continue_opaque {
            let mut pass = self.resume(ctx.encoder, CaptureDepthPass::Transmission);
            self.bind(&mut pass, globals);
            let output = ColorOutput {
                pass: ColorPass::Transmission,
                ..self.output
            };
            self.models(gpu, &mut pass, output);
            if let Some(draws) = self.draws {
                draws.batches(
                    (gpu.meshes, gpu.pipelines),
                    (gpu.device, gpu.queue),
                    &mut pass,
                    gpu.stats,
                    (output, None),
                    (self.reflections, None),
                );
            }
            self.finish_blending(gpu, &mut pass, globals, particles);
        }
    }

    pub(super) fn composite_transparency(
        &self,
        gpu: &mut MeshEncoder<'_>,
        encoder: &mut wgpu::CommandEncoder,
        transparency: &TransparencyFrame<'_>,
        globals: &wgpu::BindGroup,
        capture: Option<CaptureMultisample<'_>>,
        particles: &mut ParticlePipelines,
    ) {
        let discard = self.targets.discard == Some(CaptureDepthPass::Transparency);
        let mut pass = transparency.accumulate(
            encoder,
            self.targets.retain_depth && !discard,
            self.view.stencil_ops(false, discard),
        );
        self.view.prepare(&mut pass);
        let output = ColorOutput {
            pass: ColorPass::Weighted,
            linked_transparency: transparency.linked.is_some(),
            ..self.output
        };
        if !self.sprites.batches.models.is_empty() {
            self.bind(&mut pass, globals);
            self.models(gpu, &mut pass, output);
        }
        if self.blend.weighted_meshes
            && let Some(draws) = self.draws
        {
            self.bind(&mut pass, globals);
            draws.batches(
                (gpu.meshes, gpu.pipelines),
                (gpu.device, gpu.queue),
                &mut pass,
                gpu.stats,
                (output, None),
                (self.reflections, None),
            );
        }
        self.sprites.draw(
            particles,
            gpu.device,
            &mut pass,
            true,
            self.sprites.soft_depth,
        );
        if let Some(e) = self.extensions.filter(|_| self.blend.world_alpha) {
            self.view.prepare(&mut pass);
            e.render_world_alpha(&mut pass, gpu.device, gpu.queue, self.output);
        }
        drop(pass);
        transparency.composite(encoder, self.targets.color);
        if let Some(c) = capture {
            c.reload.set(c.keep_samples);
        }
        gpu.stats.linked_transparency_composites += u64::from(transparency.linked.is_some());
        gpu.stats.transparency_composites = gpu.stats.transparency_composites.saturating_add(1);
    }
}

/// The same ordered steps drive both the depth store decision and recording.
/// Each enabled step carries its resource, so a missing input cannot silently
/// skip a pass that the lifetime calculation relied on.
pub(super) enum Step<'a> {
    Snapshot(&'a wgpu::Buffer),
    SoftParticles,
    Screen(&'a OpaqueSurfaces),
    Panels,
    Transmission(attachments::TransmissionPass<'a>),
    Transparency(&'a TransparencyFrame<'a>),
}

pub(super) struct Sequence<'a> {
    pub steps: [Option<Step<'a>>; 6],
}
impl Sequence<'_> {
    pub(super) fn discard_at(
        &self,
        requested: bool,
        blend_after_panels: bool,
        continue_opaque: bool,
    ) -> Option<CaptureDepthPass> {
        use CaptureDepthPass as Pass;
        use depth::Use;
        depth::discard_at(
            requested,
            self.steps.iter().flatten().map(|step| match step {
                Step::Snapshot(_) => Use::Read,
                Step::SoftParticles => Use::Attachment(Pass::SoftParticles),
                Step::Screen(_) => Use::Retain,
                Step::Panels => Use::Attachment(if blend_after_panels {
                    Pass::BlendingAfterPanels
                } else {
                    Pass::Panels
                }),
                Step::Transmission(_) if continue_opaque => Use::Attachment(Pass::Transmission),
                Step::Transmission(_) => Use::None,
                Step::Transparency(target) if target.linked.is_some() => Use::Retain,
                Step::Transparency(_) => Use::Attachment(Pass::Transparency),
            }),
        )
    }
}

pub(super) struct Resolve<'a> {
    pub sequence: Sequence<'a>,
    pub opaque_depth: &'a mut OpaqueDepth,
    pub particles: &'a mut ParticlePipelines,
    pub lighting: &'a mut ScreenLighting,
    pub spatial: &'a mut spatial_capture::PanelDraws,
    pub effects: ScreenSettings,
    pub volume_depth: bool,
    pub resumed: &'a wgpu::BindGroup,
    pub linked: Option<&'a wgpu::BindGroup>,
    pub multisample: Option<CaptureMultisample<'a>>,
}

impl ColorPasses<'_> {
    pub(super) fn resolve(
        &self,
        gpu: &mut MeshEncoder<'_>,
        ctx: &mut GpuPaintContext<'_>,
        material: &mut depth::MaterialDepth<'_>,
        passes: Resolve<'_>,
    ) -> Result<(), String> {
        for step in passes.sequence.steps.into_iter().flatten() {
            match step {
                Step::Snapshot(snapshot) => self.capture_depth(
                    gpu,
                    passes.opaque_depth,
                    ctx.encoder,
                    snapshot,
                    passes.volume_depth,
                ),
                Step::SoftParticles => self.soft_particles(gpu, ctx.encoder, passes.particles),
                Step::Screen(surfaces) => self.resolve_screen(
                    gpu,
                    ctx.encoder,
                    passes.lighting,
                    surfaces,
                    passes.effects,
                    passes.particles,
                )?,
                Step::Panels => self.draw_panels(gpu, ctx, passes.spatial, passes.particles),
                Step::Transmission(capture) => self.transmit(
                    gpu,
                    ctx,
                    capture,
                    material,
                    passes.resumed,
                    passes.particles,
                ),
                Step::Transparency(transparency) => self.composite_transparency(
                    gpu,
                    ctx.encoder,
                    transparency,
                    passes.linked.unwrap_or(passes.resumed),
                    passes.multisample,
                    passes.particles,
                ),
            }
        }
        Ok(())
    }
}
