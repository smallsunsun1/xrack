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
    Capture(wgpu::LoadOp<f32>),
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

    pub(super) fn can_seed_capture(&self) -> bool {
        self.pipeline.is_some()
            && self.prepasses.scene
            && self.prepasses.requested
            && self.output.depth_format == DEPTH_FORMAT
            && pipeline::uses_material_prepass(self.output.pipeline_state)
            && self.output.pipeline_state.stencil.is_none()
            && !self.view.depthless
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
        let capture = matches!(stage, Stage::Capture(_));
        let (transmission, load) = match stage {
            Stage::Opaque(load) | Stage::Capture(load) => (false, load),
            Stage::Transmission if self.prepasses.explicit[1] => (true, wgpu::LoadOp::Load),
            Stage::Transmission => return,
        };
        let pass = DepthPass::Material {
            section: !self.view.raster_camera.sections().is_empty(),
            transmission,
            scene_opaque: self.prepasses.scene && !transmission,
            explicit: !capture && self.prepasses.explicit[usize::from(transmission)],
            cull_override: self.view.pipeline.cull,
            renderables: self.view.renderables,
            sample_count: if capture {
                multisampling::SampleCount::Single
            } else {
                self.output.sample_count
            },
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

/// A snapshot reads depth but cannot discard it. A subsequent attachment
/// can take that responsibility unless an external consumer retains depth.
#[derive(Clone, Copy)]
pub(super) enum Use {
    Attachment(CaptureDepthPass),
    Read,
    Retain,
    None,
}
pub(super) fn discard_at(
    requested: bool,
    consumers: impl IntoIterator<Item = Use>,
) -> Option<CaptureDepthPass> {
    if !requested {
        return None;
    }
    let mut last = Some(CaptureDepthPass::Opaque);
    for consumer in consumers {
        match consumer {
            Use::Attachment(pass) => last = Some(pass),
            Use::Read => last = None,
            Use::Retain => return None,
            Use::None => {}
        }
    }
    last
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

        let mut uses = Vec::new();
        let last = |uses: &[Use]| discard_at(true, uses.iter().copied());
        assert!(discard_at(false, []).is_none());
        assert!(last(&uses) == Some(Opaque));
        uses.push(Use::Read);
        assert!(last(&uses).is_none());
        for pass in [
            SoftParticles,
            Panels,
            BlendingAfterPanels,
            Transmission,
            Transparency,
        ] {
            uses.push(Use::Attachment(pass));
            assert!(last(&uses) == Some(pass));
        }
        // A linked resolve samples depth without binding it for stores.
        uses.push(Use::Retain);
        assert!(last(&uses).is_none());
        // Screen lighting preserves depth even when panels follow it.
        assert!(last(&[Use::Retain, Use::Attachment(Panels)]).is_none());
        assert!(last(&[Use::Read, Use::None]).is_none());
    }
}
