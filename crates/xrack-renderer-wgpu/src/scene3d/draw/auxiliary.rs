//! Shared poses feed the camera, shadow and occlusion passes. The pass plan
//! determines whether occlusion or shadows must be recorded first.
use super::*;

pub(super) struct Casters<'a> {
    pub prepared: &'a SceneVisibility,
    pub eligible: Option<&'a SceneVisibility>,
    pub shadows: bool,
}

pub(super) struct PoseReuse {
    pub morph: bool,
    pub shaded: bool,
}

pub(super) struct Poses {
    pub filled: Vec<Option<DeformationBinding>>,
    pub wire: Option<Vec<Option<DeformationBinding>>>,
}

impl Casters<'_> {
    // A caster outside the camera frustum can still affect a visible receiver.
    fn needs_pose(&self, index: u32, object: &SceneObject) -> bool {
        self.prepared.contains(index)
            || self.shadows
                && object.casts_shadow
                && self.eligible.is_none_or(|filter| filter.contains(index))
    }

    pub(super) fn prepare_blends(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        geometry: &SceneGeometry,
        meshes: &mut MeshCache,
        stats: &mut SceneDrawStats,
    ) {
        let blends = &mut meshes.model_blends;
        for &index in geometry.model_blends() {
            let object = &geometry.objects()[index as usize];
            if self.needs_pose(index, object) {
                blends.prepare(ctx.device, ctx.encoder, meshes.frame, &object.mesh);
            }
        }
        stats.model_blend_dispatches = blends.dispatches;
        stats.model_blend_allocations = blends.allocations;
        stats.model_blend_source_uploads = blends.source_uploads;
    }

    pub(super) fn prepare_poses(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        (deformations, meshes, uploads): (
            &mut DeformationBuffers,
            &mut MeshCache,
            &mut SceneUploads,
        ),
        objects: &[SceneObject],
        raster: RasterMode,
        reuse: PoseReuse,
    ) -> Poses {
        let filled = deformations.prepare(
            ctx.device,
            queue,
            (meshes, RasterMode::Fill),
            (reuse.morph || reuse.shaded).then_some((&mut *ctx.encoder, uploads, reuse.shaded)),
            objects,
            |index, object| self.needs_pose(index, object),
        );
        // The line shader indexes triangle corners. Auxiliary passes use the
        // compact vertex order even when color is drawn as wireframe.
        let wire = (raster == RasterMode::ShaderLine
            && objects.iter().enumerate().any(|(index, object)| {
                self.prepared.contains(index as u32)
                    && object.morph_weights().is_some()
                    && object.mesh.draw_indices().is_some()
            }))
        .then(|| {
            deformations.prepare(
                ctx.device,
                queue,
                (meshes, raster),
                None,
                objects,
                |index, _| self.prepared.contains(index),
            )
        });
        Poses { filled, wire }
    }
}

pub(super) struct OcclusionPass<'a> {
    pub view: &'a View<'a>,
    pub frame: Option<(&'a occlusion::OcclusionFrame, OcclusionSettings)>,
    pub draws: Option<&'a MeshColorDraws<'a>>,
    pub uniforms: &'a wgpu::Buffer,
    pub depth_plan: Option<&'a ColorPlan>,
    pub lod_fade: bool,
}

impl OcclusionPass<'_> {
    pub(super) fn record(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        gpu: &mut MeshEncoder<'_>,
        occlusion: &mut AmbientOcclusion,
    ) {
        let Some((frame, settings)) = self.frame else {
            return;
        };
        let camera = self.view.raster_camera;
        // Incremental AO can upload history between passes. The complete
        // depth/evaluate/filter path has no intervening native copies.
        let _block = (frame.depth_dirty && frame.softening_dirty)
            .then(|| crate::viewport_gpu_timing::deferred::consecutive(ctx.encoder));
        if frame.depth_dirty
            && let Some(draws) = self.draws
        {
            let depth = occlusion.depth_pipeline.get_or_insert_with(|| {
                DepthPipelines::new(
                    gpu.device,
                    &gpu.pipelines.materials[0],
                    &gpu.pipelines.deformations,
                    wgpu::DepthBiasState::default(),
                )
            });
            let depth_draws = MeshColorDraws {
                plan: self.depth_plan,
                region: CaptureRegion::Full,
                ..*draws
            };
            let stage = DepthPass::Auxiliary {
                section: !camera.sections().is_empty(),
                renderables: self.view.renderables,
                reverse_winding: camera.reverses_winding(),
                reverse_depth: self.view.reverse_depth,
                lod_fade: self.lod_fade,
            };
            let _stage = crate::viewport_gpu_timing::deferred::Producer::Depth.enter();
            let (commands, shared) = depth_draws.depth_prepass(
                (gpu.meshes, depth),
                (gpu.device, gpu.queue),
                ctx.encoder,
                &frame.depth,
                self.uniforms,
                (stage, wgpu::LoadOp::Clear(camera.depth_clear())),
            );
            gpu.stats.shared_depth_draws += shared;
            gpu.stats.occlusion_depth_draws =
                gpu.stats.occlusion_depth_draws.saturating_add(commands);
        }
        let stats = &mut gpu.stats;
        if frame.occlusion_dirty || frame.softening_dirty {
            occlusion.evaluate(ctx.device, ctx.encoder, frame, *camera, settings);
            stats.occlusion_profile_decisions = occlusion.decisions;
            stats.occlusion_profile_ns = occlusion.medians;
        }
        if frame.occlusion_dirty {
            let pixels = u64::from(frame.area[2]) * u64::from(frame.area[3]);
            stats.occlusion_evaluations = stats.occlusion_evaluations.saturating_add(1);
            stats.occlusion_pixels = stats.occlusion_pixels.saturating_add(pixels);
            stats.occlusion_sample_slots = stats
                .occlusion_sample_slots
                .saturating_add(pixels * u64::from(settings.samples));
        }
        if frame.softening_dirty {
            stats.occlusion_softening_passes += 1;
        }
    }
}

pub(super) struct Lighting<'a> {
    pub lights: wgpu::Buffer,
    pub clusters: Option<super::super::lighting::ClusterDispatch>,
    pub shadow: &'a shadow::ShadowAtlas,
    pub matrices: wgpu::Buffer,
    pub guides: Option<Arc<[xrack_runtime::PhysicsDebugVertex]>>,
}

pub(super) enum LightStorage {
    Immutable,
    Direct,
    Shaded { cache_rendering: bool },
}

impl<'a> Lighting<'a> {
    pub(super) fn upload(
        ctx: &mut GpuPaintContext<'_>,
        stats: &mut SceneDrawStats,
        (buffers, projections, uploads): (
            &mut LightBuffers,
            &mut UniformUploads,
            &mut SceneUploads,
        ),
        lights: LightSet,
        shadow: shadow::ShadowFrame<'a>,
        storage: LightStorage,
    ) -> Self {
        stats.last_forward_lights = lights.lights().len() as u32;
        let (lights, clusters) = if !matches!(storage, LightStorage::Immutable) {
            buffers.live(
                ctx.device,
                ctx.encoder,
                uploads,
                lights,
                shadow.atlas.slots,
                matches!(
                    storage,
                    LightStorage::Shaded {
                        cache_rendering: true
                    }
                ),
            )
        } else {
            (buffers.get(ctx.device, lights, shadow.atlas.slots), None)
        };
        stats.light_buffer_uploads = buffers.uploads;
        stats.light_header_updates = buffers.header_updates;
        stats.cluster_build_dispatches = buffers.dispatches;
        stats.particle_shadow_draws = shadow.particle_draws;
        stats.shadow_fit_bounds = shadow.fit_bounds;
        stats.shadow_atlas_bytes = shadow.atlas.bytes;
        stats.shadow_packed_passes = shadow.packed_passes;
        let guides = shadow.guides;
        let shadow = shadow.atlas;
        let matrices = if matches!(storage, LightStorage::Shaded { .. }) && !shadow.device_fit {
            projections
                .upload(
                    ctx.device,
                    ctx.encoder,
                    uploads,
                    "XRack live shadow projections",
                    &shadow.matrix_bytes,
                )
                .0
        } else {
            shadow.matrices(ctx.device)
        };
        Self {
            lights,
            clusters,
            shadow,
            matrices,
            guides,
        }
    }
}

impl Frame<'_> {
    pub(super) fn shadow_request<'a>(
        &'a self,
        frozen: &mut shadow_debug::FrozenCameras,
        light: &surfaces::Illumination,
        particles: &'a ParticleBatches,
    ) -> Option<ShadowRequest<'a>> {
        let node = self.source.node;
        let camera = *self.view.camera;
        let cascade_camera = self.source.owner().map_or(camera, |owner| {
            frozen.reference(owner, node.boolean("shadow-freeze-camera", false), camera)
        });
        ShadowRequest::for_view(
            node,
            (
                self.objects().filter(|_| self.eligibility.count != 0),
                &particles.models,
            ),
            light.lights.lights(),
            (camera, cascade_camera),
            (self.path, self.source.shadow_debug),
            (
                self.eligibility.native.as_ref(),
                self.table_draw
                    .and_then(|draw| Some((self.source.model?.table_projection()?, &draw.seed))),
            ),
            if light.scattering.strength > 0.0 {
                volumetric_fog::receiver_corners(&self.surroundings.fog_volumes)
            } else {
                None
            },
        )
    }
}

pub(super) struct ReplayConditions {
    pub has_shadows: bool,
    pub has_ao: bool,
    pub capturing: bool,
    pub screen: bool,
    pub has_lightmaps: bool,
    pub raster: RasterMode,
    pub known_inputs: bool,
    pub has_replays: bool,
}

impl PoseReuse {
    pub(super) fn for_view(
        frame: &Frame<'_>,
        illumination: &surfaces::Illumination,
        blend: &Blending,
        replay: bool,
        c: ReplayConditions,
    ) -> Self {
        let view = &frame.view;
        let env = &frame.surroundings;
        let shaded = shaded_bundles()
            && (c.has_shadows || c.has_ao)
            && !view.offscreen
            && !c.capturing
            && !view.depthless
            && c.known_inputs
            && view.region.pixels(view.raster_size).is_some()
            && view.inline_origin.is_none()
            && c.raster == RasterMode::Fill
            && !frame.geometry.is_some_and(|g| g.lod_fade)
            && !c.screen
            && env.probes.is_none()
            && !env.has_material_probes
            && !c.has_lightmaps
            && !c.has_replays
            && replay;
        let morph = blend.sorted_meshes
            && !view.offscreen
            && !blend.weighted
            && !view.raster_camera.is_orthographic()
            && !c.has_shadows
            && illumination.compact_view
            && illumination.global_directional_count.is_some()
            && env.environment.is_none()
            && env.probes.is_none();
        Self { shaded, morph }
    }
}

impl Poses {
    pub(super) fn bindings<'a>(
        &'a self,
        buffers: &'a instances::InstanceBuffers,
        instances: Option<&'a InstanceSet>,
        lod_fade: bool,
        shader_constants: &'a CaptureShaderConstants,
    ) -> GeometryBindings<'a> {
        let instance_buffer = instances.map_or(&buffers.empty, |set| &set.buffer);
        GeometryBindings {
            instances: instance_buffer,
            instance_data: instances
                .and_then(|set| set.data.as_ref())
                .map(|data| &data.buffer),
            offsets: instances.map_or(&[], |set| set.buffer_offsets()),
            zero_data: &buffers.zero_data,
            deformations: &self.filled,
            wire_deformations: self.wire.as_deref(),
            lod_fade,
            shader_constants,
        }
    }

    pub(super) fn occlusion_source<'a>(
        &'a self,
        frame: &Frame<'a>,
        instances: &'a Arc<InstanceSet>,
        visibility: Option<&'a Arc<SceneVisibility>>,
        items: &'a ItemTextureViews,
        shader_constants: &'a CaptureShaderConstants,
    ) -> Option<OcclusionSource<'a>> {
        let view = &frame.view;
        Some(OcclusionSource {
            projection: frame
                .table_draw
                .and_then(|_| frame.source.model?.table_projection()),
            scissor: frame
                .source
                .viewport
                .filter(|_| view.inline_origin.is_none() && frame.extensions.is_none())
                .and_then(|v| v.scissor),
            instances,
            visibility,
            objects: frame.objects()?,
            deformation: &self.filled,
            items,
            renderables: view.renderables,
            shader_constants,
        })
    }
}
