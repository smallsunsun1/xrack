//! Destination-specific inputs and CPU-side decisions made before recording a view.
use super::*;

pub(super) struct DrawTarget<'a> {
    pub(super) cubes: &'a [ProbeCube],
    pub(super) captures: &'a CaptureViews,
    pub(super) panels: &'a [&'a spatial_capture::Panel],
    pub(super) output: Destination<'a>,
}

pub(super) enum Destination<'a> {
    Viewport(&'a Viewport<'a>),
    ColorCapture(&'a ColorCapture<'a>),
    Reflection {
        particles: Option<ReflectionParticles<'a>>,
        items: Option<&'a FrozenItemTextures>,
    },
}

pub(super) struct Viewport<'a> {
    pub(super) sample: Option<&'a AaSample>,
    pub(super) owner: effect_history::Owner<'a>,
    pub(super) inline: Option<InlineViewport<'a>>,
    pub(super) retain_display: bool,
    pub(super) scissor: Option<[f64; 4]>,
    pub(super) extension_redraw: Option<&'a std::cell::Cell<bool>>,
}

pub(super) struct ColorCapture<'a> {
    pub(super) geometry: Option<NamedGeometry<'a>>,
    pub(super) renderables: CaptureRenderables,
    pub(super) models: &'a CaptureModels,
    pub(super) pipeline_state: CapturePipelineState,
    pub(super) region: CaptureRegion,
    pub(super) depth_clear: f32,
    pub(super) depth_format: wgpu::TextureFormat,
    pub(super) stencil: Option<&'a StencilPass>,
    pub(super) override_material: Option<&'a Arc<CaptureMaterial>>,
    pub(super) augment: Option<&'a CaptureAugment>,
    pub(super) shader_constants: &'a CaptureShaderConstants,
    pub(super) composite: Option<CompositeInput<'a>>,
    pub(super) extension: Option<CaptureExtension<'a>>,
    pub(super) shared: Option<SharedCaptureStage<'a>>,
    pub(super) multisample: Option<CaptureMultisample<'a>>,
    pub(super) samples: multisampling::SampleCount,
    pub(super) loads: CaptureLoads,
    pub(super) discard_depth_stencil: bool,
    pub(super) attachment_blends:
        Option<&'a Arc<[xrack_runtime::scene_effect::CaptureAttachmentBlend]>>,
}

impl<'a> DrawTarget<'a> {
    pub(super) fn viewport(&self) -> Option<&Viewport<'a>> {
        match &self.output {
            Destination::Viewport(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn color_capture(&self) -> Option<&ColorCapture<'a>> {
        match &self.output {
            Destination::ColorCapture(capture) => Some(capture),
            _ => None,
        }
    }
}

pub(super) struct DepthPlan<'a> {
    pub(super) format: wgpu::TextureFormat,
    pub(super) supplied: Option<&'a wgpu::TextureView>,
    pub(super) initial: wgpu::LoadOp<f32>,
    pub(super) clear: f32,
    pub(super) custom_clear: bool,
    pub(super) reversed: bool,
    pub(super) disabled: bool,
    pub(super) discard: bool,
    pub(super) stencil: Option<&'a StencilPass>,
    pub(super) shared: Option<SharedCaptureStage<'a>>,
}

impl<'a> DepthPlan<'a> {
    pub(super) fn new(target: &DrawTarget<'a>, node: &Node, camera: Option<SceneCamera>) -> Self {
        let capture = target.color_capture();
        let shared = capture.and_then(|c| c.shared);
        let stencil = capture.and_then(|c| c.stencil);
        let authored = capture.map_or(1.0, |c| c.depth_clear);
        let reversed = camera.is_some_and(|camera| camera.reverse_depth());
        let clear = if reversed { 1.0 - authored } else { authored };
        let previous = shared.is_some_and(|stage| stage.load)
            || capture.is_some_and(|c| c.loads.depth_stencil);
        Self {
            supplied: shared
                .map(|stage| stage.depth)
                .or(stencil.map(|pass| &pass.view)),
            initial: if previous {
                wgpu::LoadOp::Load
            } else {
                wgpu::LoadOp::Clear(clear)
            },
            format: capture.map_or(DEPTH_FORMAT, |c| c.depth_format),
            custom_clear: authored != 1.0,
            reversed,
            clear,
            disabled: target.viewport().is_some() && !node.boolean("depth-test", true),
            discard: capture.is_some_and(|c| c.discard_depth_stencil),
            stencil,
            shared,
        }
    }
}

pub(super) struct RasterArea {
    pub(super) requested: [u32; 2],
    pub(super) region: CaptureRegion,
    pub(super) display: CaptureRegion,
}

impl DrawTarget<'_> {
    pub(super) fn raster_area(
        &self,
        node: &Node,
        camera: Option<SceneCamera>,
        ctx: &GpuPaintContext<'_>,
    ) -> RasterArea {
        let viewport = self.viewport();
        let scissor = viewport.and_then(|v| v.scissor);
        let requested = if viewport.is_some() && camera.is_some() {
            supersampling::extent(
                ctx.device,
                ctx.size,
                node.float("supersampling").unwrap_or(1.0),
            )
        } else {
            ctx.size
        };
        let region = match &self.output {
            Destination::Viewport(view) => CaptureRegion::scissor(scissor, requested)
                .translated(view.inline.map_or([0, 0], |v| v.origin)),
            Destination::ColorCapture(capture) => capture.region,
            Destination::Reflection { .. } => CaptureRegion::Full,
        };
        RasterArea {
            requested,
            region,
            display: CaptureRegion::scissor(scissor, ctx.size),
        }
    }
}

fn intersect(
    a: Option<Arc<SceneVisibility>>,
    b: Option<Arc<SceneVisibility>>,
) -> Option<Arc<SceneVisibility>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(SceneVisibility::intersect(&a, &b)),
        (a, b) => a.or(b),
    }
}

impl DrawTarget<'_> {
    /// Account for the layer and distance filters before the viewport's
    /// explicit model selection. The renderer reports those counters separately.
    pub(super) fn visible_objects(
        &self,
        node: &Node,
        model: Option<&xrack_runtime::scene3d::SceneModel>,
        geometry: Option<&SceneGeometry>,
        camera: Option<&SceneCamera>,
        stats: &mut SceneDrawStats,
    ) -> Option<Arc<SceneVisibility>> {
        let geometry = geometry?;
        let mut visible = None;
        if let Some(camera) = camera {
            let mut layers = geometry.layer_visibility(camera.layer_mask());
            if matches!(self.output, Destination::Reflection { .. }) {
                layers = intersect(layers, geometry.reflection_visibility());
            }
            let total = geometry.objects().len();
            let layer_count = layers.as_ref().map_or(total, |mask| mask.visible_count());
            visible = intersect(layers, geometry.distance_visibility(camera.eye_position()));
            let eligible = visible.as_ref().map_or(total, |mask| mask.visible_count());
            stats.layer_filtered_instances = stats
                .layer_filtered_instances
                .saturating_add((total - layer_count) as u64);
            stats.distance_filtered_instances = stats
                .distance_filtered_instances
                .saturating_add((layer_count - eligible) as u64);
        }
        if self.viewport().is_some() {
            let selected = model
                .zip(viewport_models(node))
                .and_then(|(model, models)| geometry.model_visibility(model, models));
            visible = intersect(visible, selected);
        }
        visible
    }
}
