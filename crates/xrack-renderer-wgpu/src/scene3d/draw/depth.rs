//! Depth lifetime across material prepasses, temporary Hi-Z, and color subpasses.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Prepasses {
    pub explicit: [bool; 2],
    pub scene: bool,
    pub requested: bool,
    pub hiz: bool,
}

pub(super) enum Stage {
    Opaque(wgpu::LoadOp<f32>),
    Transmission,
}

pub(super) struct MaterialDepth<'a> {
    pipeline: Option<&'a mut DepthPipelines>,
    uniforms: &'a wgpu::Buffer,
    view: &'a View<'a>,
    output: ColorOutput<'a>,
    prepasses: Prepasses,
}

impl<'a> MaterialDepth<'a> {
    pub(super) fn new(
        view: &'a View<'a>,
        cache: &'a mut HashMap<wgpu::TextureFormat, DepthPipelines>,
        gpu: &MeshEncoder<'_>,
        depth_format: wgpu::TextureFormat,
        uniforms: &'a wgpu::Buffer,
        output: ColorOutput<'a>,
        prepasses: Prepasses,
    ) -> Self {
        let depth_pipeline = (prepasses.opaque() || prepasses.explicit[1]).then(|| {
            cache.entry(depth_format).or_insert_with(|| {
                DepthPipelines::with_format(
                    gpu.device,
                    &gpu.pipelines.materials[0],
                    &gpu.pipelines.deformations,
                    wgpu::DepthBiasState::default(),
                    depth_format,
                )
            })
        });
        Self {
            pipeline: depth_pipeline,
            uniforms,
            view,
            output,
            prepasses,
        }
    }

    pub(super) fn record(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        gpu: &mut MeshEncoder<'_>,
        draws: Option<&MeshColorDraws<'_>>,
        stage: Stage,
        depth: &wgpu::TextureView,
    ) {
        let Some((pipeline, draws)) = self.pipeline.as_deref_mut().zip(draws) else {
            return;
        };
        let (transmission, load) = match stage {
            Stage::Opaque(load) => (false, load),
            Stage::Transmission if self.prepasses.explicit[1] => (true, wgpu::LoadOp::Load),
            Stage::Transmission => return,
        };
        let pass = DepthPass::Material {
            section: !self.view.raster_camera.sections().is_empty(),
            transmission,
            scene_opaque: self.prepasses.scene && !transmission,
            explicit: self.prepasses.explicit[usize::from(transmission)],
            cull_override: self.view.pipeline.cull,
            renderables: self.view.renderables,
            sample_count: self.output.sample_count,
            reverse_winding: self.output.reverse_winding,
            reverse_depth: self.view.reverse_depth,
            lod_fade: self.output.lod_fade,
        };
        let (count, shared) = draws.depth_prepass(
            (gpu.meshes, pipeline),
            (ctx.device, gpu.queue),
            ctx.encoder,
            depth,
            self.uniforms,
            (pass, load),
        );
        gpu.stats.shared_depth_draws += shared;
        gpu.stats.material_depth_prepass_draws += count;
    }
}

#[derive(Default)]
pub(super) struct LastUse {
    pub screen: bool,
    pub transparency: bool,
    pub linked: bool,
    pub transmission: bool,
    pub panels: bool,
    pub blend_after_panels: bool,
    pub deferred_sprites: bool,
    pub snapshot: bool,
}

impl LastUse {
    /// Test consumers in reverse submission order. A later sampled read
    /// without a writable attachment cannot be the discard pass.
    pub(super) fn discard_at(&self, requested: bool) -> Option<CaptureDepthPass> {
        use CaptureDepthPass::*;
        if !requested || self.screen {
            None
        } else if self.transparency {
            (!self.linked).then_some(Transparency)
        } else if self.transmission {
            Some(Transmission)
        } else if self.panels {
            Some(if self.blend_after_panels {
                BlendingAfterPanels
            } else {
                Panels
            })
        } else if self.deferred_sprites {
            Some(SoftParticles)
        } else {
            (!self.snapshot).then_some(Opaque)
        }
    }
}

impl Prepasses {
    pub(super) fn opaque(self) -> bool {
        self.explicit[0] || self.scene
    }

    // A temporary Hi-Z producer must not change depth ties or alpha
    // coverage in the color pass.
    pub(super) fn color_load(&self, initial: wgpu::LoadOp<f32>) -> wgpu::LoadOp<f32> {
        if self.explicit[0] || (self.scene && self.requested) {
            wgpu::LoadOp::Load
        } else {
            initial
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_hiz_keeps_the_original_color_depth_load() {
        use wgpu::LoadOp::{Clear, Load};
        let mut passes = Prepasses {
            explicit: [false, true],
            scene: true,
            requested: false,
            hiz: true,
        };
        assert!(passes.opaque());
        assert_eq!(passes.color_load(Clear(0.0)), Clear(0.0));
        assert_eq!(passes.color_load(Load), Load);
        passes.requested = true;
        assert_eq!(passes.color_load(Clear(1.0)), Load);
        passes.scene = false;
        assert_eq!(passes.color_load(Clear(1.0)), Clear(1.0));
        passes.explicit[0] = true;
        assert_eq!(passes.color_load(Clear(1.0)), Load);
    }

    #[test]
    fn discard_tracks_the_last_consumer() {
        use CaptureDepthPass::*;
        let mut usage = LastUse::default();
        assert!(usage.discard_at(false).is_none());
        assert!(usage.discard_at(true) == Some(Opaque));
        usage.snapshot = true;
        assert!(usage.discard_at(true).is_none());
        usage.deferred_sprites = true;
        assert!(usage.discard_at(true) == Some(SoftParticles));
        usage.panels = true;
        assert!(usage.discard_at(true) == Some(Panels));
        usage.blend_after_panels = true;
        assert!(usage.discard_at(true) == Some(BlendingAfterPanels));
        usage.transmission = true;
        assert!(usage.discard_at(true) == Some(Transmission));
        usage.transparency = true;
        assert!(usage.discard_at(true) == Some(Transparency));
        usage.linked = true;
        assert!(usage.discard_at(true).is_none());
        usage.linked = false;
        usage.screen = true;
        assert!(usage.discard_at(true).is_none());
    }
}
