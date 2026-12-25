//! Select a reusable bundle only when the pass can be replayed with identical
//! bindings and order. Command observers always see the individual draw calls.
use super::*;

/// Only present if transparent meshes need a separate draw. Direct draws
/// have no cache key. The key stays on the stack even on a cache miss.
#[derive(Default)]
pub(super) struct TransparentDraw {
    key: Option<TransparentBundleKey>,
}

pub(super) struct MeshPass<'a> {
    pub(super) bundle: MeshBundlePass<'a>,
    pub(super) queue: &'a wgpu::Queue,
    pub(super) output: ColorOutput<'a>,
    pub(super) camera: &'a SceneCamera,
    pub(super) raster_camera: &'a SceneCamera,
    pub(super) reflections: ColorEnvironments<'a>,
    pub(super) lightmaps: Option<&'a LightmapBindings<'a>>,
}

pub(super) struct ReplayPolicy {
    pub(super) standalone: bool,
    pub(super) shaded_replay: bool,
    pub(super) has_shadows: bool,
    pub(super) has_occlusion: bool,
    pub(super) sorted_without_grid: bool,
}

impl MeshPass<'_> {
    fn reusable_bindings(
        &self,
        draws: &MeshColorDraws<'_>,
        policy: &ReplayPolicy,
        shaded: bool,
    ) -> Option<MeshBundleBindings> {
        let output = self.bundle.output;
        let ordinary = draws.triangles.is_none()
            && (output.compact_view
                || (draws.plan.is_some_and(|p| p.indirect.is_some())
                    && !self.raster_camera.has_custom_projection()
                    && output.no_sections))
            && output.direct_lighting
            && output.global_directional_count.is_some()
            && !policy.has_shadows
            && !policy.has_occlusion;
        let compatible = (ordinary || shaded)
            && SceneUploads::supported(self.bundle.device)
            && policy.standalone
            && (shaded || draws.region == CaptureRegion::Full)
            && self.lightmaps.is_none()
            && !output.stenciled()
            && output.pipeline_state == CapturePipelineState::default()
            && output.capture_geometry.is_none()
            && !output.lod_fade
            && !output.debug_material
            && output.attachment_blends.is_none();
        if !compatible {
            return None;
        }
        let (globals, environment) = self.bundle.bindings;
        draws.bundle_bindings(globals, environment, output)
    }

    fn transparent_draw(
        &self,
        draws: &MeshColorDraws<'_>,
        bindings: Option<MeshBundleBindings>,
        bundle_key: Option<&mut OpaqueBundleKey>,
    ) -> Option<TransparentDraw> {
        if self.raster_camera.is_orthographic()
            && let Some(key) = bundle_key
        {
            let alpha: Vec<_> = draws
                .transparent_batches(self.output, self.camera, self.reflections)
                .collect();
            if alpha.iter().all(|draw| {
                bundle_mesh_compatible(&draw.mesh)
                    && draws
                        .geometry
                        .deformation_for(draw.instances.start, self.output.raster)
                        .is_none()
            }) {
                key.transparent = Some(alpha);
                return None;
            }
        }
        let key = bindings.and_then(|bindings| {
            draws.transparent_bundle_key(bindings, self.output, self.camera, self.reflections)
        });
        Some(TransparentDraw { key })
    }

    pub(super) fn opaque(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        draws: &MeshColorDraws<'_>,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        cache: &mut VecDeque<MeshBundle<OpaqueBundleKey>>,
        stats: &mut SceneDrawStats,
        policy: ReplayPolicy,
    ) -> Option<TransparentDraw> {
        let opaque_output = self.bundle.output;
        let output = self.output;
        let reflections = self.reflections;
        let use_bundle = !pass.records_commands();
        let shaded = policy.shaded_replay
            && use_bundle
            && opaque_output.no_sections
            && opaque_output.draws_geometry()
            && !opaque_output.linked_transparency
            && !opaque_output.model_particles
            && reflections.local.is_none();
        let bindings = self.reusable_bindings(draws, &policy, shaded);
        let mut bundle_key = bindings.as_ref().and_then(|bindings| {
            draws.opaque_bundle_key(
                (meshes, self.bundle.device, self.queue),
                bindings.clone(),
                opaque_output,
                orthographic_indices::View::new(self.raster_camera, draws.point_extent)
                    // Only the camera color pass uses these indices. Shadow
                    // casters must keep the full mesh seen from the light.
                    .filter(|_| {
                        !shaded
                            || (draws.region == CaptureRegion::Full
                                && draws.triangles.is_none()
                                && draws.geometry.deformations.iter().all(Option::is_none))
                    }),
            )
        });
        let transparent =
            if !shaded && use_bundle && policy.sorted_without_grid && draws.plan.is_none() {
                self.transparent_draw(draws, bindings, bundle_key.as_mut())
            } else {
                Some(TransparentDraw::default())
            };
        #[cfg(target_os = "macos")]
        if !shaded
            && use_bundle
            && opaque_output.compact_projection == CompactProjection::Perspective
            && pipelines.can_prepare_compact_pipelines()
            && let Some(key) = &bundle_key
        {
            let alpha = transparent.as_ref().and_then(|draw| draw.key.as_ref());
            pipelines.prepare_compact_pipelines(self.bundle.device, |add| {
                draws.visit_compact_pipeline_keys(
                    self.bundle.device,
                    self.queue,
                    meshes,
                    (key, alpha),
                    (opaque_output, output),
                    add,
                );
            });
        }
        let tracked = shaded && policy.has_shadows && policy.has_occlusion && bundle_key.is_some();
        let animated = tracked
            && bundle_key
                .as_ref()
                .is_some_and(|k| k.draws.iter().any(|draw| draw.deformation.is_some()));
        stats.shaded_bundle_candidates += u64::from(tracked);
        let prior_draws = stats.color_draws;
        let hit = self
            .bundle
            .draw(pass, cache, bundle_key, stats, |pass, stats, key| {
                draws.batches(
                    (meshes, pipelines),
                    (self.bundle.device, self.queue),
                    pass,
                    stats,
                    (opaque_output, key.map(|key| key.draws.as_slice())),
                    (reflections, self.lightmaps),
                );
                if let Some(alpha) = key.and_then(|key| key.transparent.as_deref()) {
                    draws.paint_sorted_batches(
                        (meshes, pipelines),
                        (self.bundle.device, self.queue),
                        pass,
                        stats,
                        (output, self.camera, reflections, None),
                        alpha.iter().cloned(),
                    );
                }
            });
        stats.viewport_bundle_hits += u64::from(hit);
        if hit && tracked {
            stats.shaded_bundle_hits += 1;
            stats.animated_bundle_hits += u64::from(animated);
            stats.bundled_shaded_draws += stats.color_draws - prior_draws;
        }
        transparent
    }

    pub(super) fn transparent(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        draws: &MeshColorDraws<'_>,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        cache: &mut VecDeque<MeshBundle<TransparentBundleKey>>,
        stats: &mut SceneDrawStats,
        draw: TransparentDraw,
    ) {
        let output = self.output;
        let reflections = self.reflections;
        if self.lightmaps.is_some() {
            pass.set_bind_group(0, self.bundle.bindings.0, &[]);
        }
        let hit = self
            .bundle
            .draw(pass, cache, draw.key, stats, |pass, stats, key| {
                if let Some(key) = key {
                    draws.paint_sorted_batches(
                        (meshes, pipelines),
                        (self.bundle.device, self.queue),
                        pass,
                        stats,
                        (output, self.camera, reflections, None),
                        key.draws.iter().map(|(batch, _)| batch.clone()),
                    );
                } else {
                    draws.sorted_transparency(
                        (meshes, pipelines),
                        (self.bundle.device, self.queue),
                        pass,
                        stats,
                        output,
                        self.camera,
                        reflections,
                    );
                }
            });
        stats.viewport_transparent_bundle_hits += u64::from(hit);
    }
}
