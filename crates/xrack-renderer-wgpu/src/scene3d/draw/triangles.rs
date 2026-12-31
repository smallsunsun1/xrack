//! Geometry may run ahead of shadows only when it is independent of
//! depth, extensions and dynamic lightmaps. Both schedules use the same inputs.
use super::*;

pub(super) struct TrianglePass<'a> {
    pub view: &'a View<'a>,
    pub eligible: bool,
    pub scene_depth: bool,
    pub path: world::TrianglePath,
    pub calibration: Option<&'a mut render_world::calibration::Calibration>,
    pub light_class: u32,
    pub samples: u32,
    pub native: &'a mut render_world::triangles::Native,
}

impl TrianglePass<'_> {
    pub(super) fn prepare(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        meshes: &mut MeshCache,
        stats: &mut SceneDrawStats,
        draws: Option<&MeshColorDraws<'_>>,
        depth: Option<&world::ViewDepth>,
        lighting: &mut ScreenLighting,
    ) -> Option<render_world::triangles::Draws> {
        if !self.eligible {
            return None;
        }
        let batch = draws?;
        let size = self.view.raster_size;
        let area = self.view.region.pixels(size)?;
        let marker = crate::feature_profile::begin("geometry");
        let result = self.native.prepare(
            (ctx.device, ctx.encoder, queue, meshes),
            batch,
            (*self.view.raster_camera, size, area, self.samples),
            (self.path, self.calibration.as_deref_mut(), self.light_class),
            depth,
            stats,
            lighting,
        );
        if let Some(m) = marker {
            m.finish(
                if result.is_empty() {
                    "hardware"
                } else if depth.is_some() {
                    "hybrid with depth"
                } else {
                    "hybrid"
                },
                None,
                0,
            );
        }
        Some(result)
    }
}

pub(super) struct Schedule<'a> {
    pub lights: &'a LightSet,
    pub extensions: bool,
    pub groups: crate::render_feature::NativeGroups,
    pub indirect: xrack_runtime::scene3d::forward_view::Indirect,
    pub shadows: bool,
    pub occlusion: Option<&'a occlusion::OcclusionFrame>,
    pub samples: u32,
    pub hdr: bool,
}

pub(super) struct DepthInputs<'a> {
    pub pyramid: &'a mut Option<world::ScenePyramid>,
    pub texture: &'a wgpu::TextureView,
    pub receiver: Option<&'a world::ViewDepth>,
    pub indirect: bool,
    pub lightmapped: bool,
}

impl TrianglePass<'_> {
    pub(super) fn schedule(
        &self,
        device: &wgpu::Device,
        planner: Option<&mut render_world::Planner>,
        draws: Option<&MeshColorDraws<'_>>,
        schedule: Schedule<'_>,
    ) -> (
        render_world::Plan,
        Option<xrack_runtime::scene3d::forward_view::View>,
    ) {
        let Some(planner) = planner else {
            return (render_world::Plan::default(), None);
        };
        let geometry = planner.schedules_geometry(schedule.groups)
            && self.eligible
            && !self.scene_depth
            && self.path != world::TrianglePath::Hardware
            && draws.is_some_and(|batch| {
                batch.set.lightmap_parameters.is_none()
                    && render_world::triangles::has_candidates(
                        device,
                        batch,
                        self.path,
                        self.calibration.is_some(),
                    )
            });

        let mut view = xrack_runtime::scene3d::forward_view::View {
            geometry,
            world: schedule.extensions,
            shadow: schedule.shadows,
            depth: schedule.occlusion.is_some_and(|f| f.depth_dirty),
            evaluate: schedule.occlusion.is_some_and(|f| f.occlusion_dirty),
            soften: schedule.occlusion.is_some_and(|f| f.softening_dirty),
            indirect: schedule.indirect,
            samples: schedule.samples,
            resolve: schedule.hdr,
            ..Default::default()
        };
        let plan = planner.plan(schedule.lights.lights(), &mut view);
        (plan, Some(view))
    }

    /// Early packets must not depend on the current scene's depth or extensions.
    pub(super) fn early(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        gpu: &mut MeshEncoder<'_>,
        plan: render_world::Plan,
        extensions: bool,
        draws: Option<&MeshColorDraws<'_>>,
        lighting: &mut ScreenLighting,
    ) -> Option<render_world::triangles::Draws> {
        if !plan.geometry_first || self.scene_depth || extensions {
            return None;
        }
        self.prepare(
            ctx,
            gpu.queue,
            gpu.meshes,
            gpu.stats,
            draws.filter(|b| b.set.lightmap_parameters.is_none()),
            None,
            lighting,
        )
    }

    pub(super) fn finish(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        gpu: &mut MeshEncoder<'_>,
        early: Option<render_world::triangles::Draws>,
        draws: Option<&MeshColorDraws<'_>>,
        inputs: DepthInputs<'_>,
        lighting: &mut ScreenLighting,
    ) -> render_world::triangles::Draws {
        let ordinary_depth =
            // A supplied receiver already owns the visibility intervals for
            // this draw. Do not reduce a second attachment only to discard it.
            if inputs.receiver.is_none() && self.scene_depth && self.eligible && !inputs.lightmapped && !inputs.indirect {
                world::ScenePyramid::record(
                    inputs.pyramid,
                    ctx.device,
                    ctx.encoder,
                    inputs.texture,
                    self.view.raster_size,
                    self.view.reverse_depth,
                )
            } else {
                None
            };
        gpu.stats.scene_depth_pyramids += u64::from(ordinary_depth.is_some());
        early
            .or_else(|| {
                self.prepare(
                    ctx,
                    gpu.queue,
                    gpu.meshes,
                    gpu.stats,
                    draws.filter(|_| !inputs.lightmapped),
                    inputs.receiver.or(ordinary_depth.as_ref()),
                    lighting,
                )
            })
            .unwrap_or_default()
    }
}

impl View<'_> {
    pub(super) fn supports_triangles(&self, output: ColorOutput<'_>) -> bool {
        !self.depthless
            && !self.offscreen
            && self.inline_origin.is_none()
            && !output.lod_fade
            && !output.stenciled()
            && output.raster == RasterMode::Fill
            && output.pipeline_state == CapturePipelineState::default()
    }
}
