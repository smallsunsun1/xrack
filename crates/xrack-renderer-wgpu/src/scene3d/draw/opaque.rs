//! Opaque target setup, background composition, then mesh replay.
//! A screen-space resolve, a transmission capture or a 2D panel can postpone
//! blending. Otherwise transparent draws finish in the same pass.
use super::*;

pub(super) struct Background<'a> {
    pub ordered: bool,
    pub skybox: bool,
    pub fog: bool,
    pub custom_clear: bool,
    pub depth_clear: f32,
    pub load_color: bool,
    pub screen_sky: bool,
    pub sky_group: Option<&'a wgpu::BindGroup>,
    pub skybox_bindings: Option<&'a wgpu::BindGroup>,
    pub composite: Option<CompositeInput<'a>>,
    pub ground_grid: Option<grid::GridSettings>,
}

impl Background<'_> {
    pub(super) fn has_composites(&self, extensions: Option<&PreparedExtensions<'_>>) -> bool {
        self.composite.is_some() || extensions.is_some_and(|e| e.replacements().next().is_some())
    }
}

pub(super) struct OpaqueStage<'a> {
    pub color: &'a ColorPasses<'a>,
    pub background: Background<'a>,
    pub surfaces: Option<&'a OpaqueSurfaces>,
    pub has_composites: bool,
    pub composites: &'a mut CompositeInputs,
    pub grid: &'a mut Option<grid::GridPass>,
}

pub(super) struct MeshCacheState<'a> {
    pub builds: Option<&'a crate::viewport_gpu_timing::BundleBuilds>,
    pub planner: Option<&'a mut render_world::Planner>,
    pub opaque: &'a mut VecDeque<MeshBundle<OpaqueBundleKey>>,
    pub transparent: &'a mut VecDeque<MeshBundle<TransparentBundleKey>>,
    #[cfg(any(
        target_os = "ios",
        target_os = "windows",
        all(test, not(target_arch = "wasm32"))
    ))]
    pub first_draw: Option<&'a mut first_draw::Batch>,
}

pub(super) struct Replay {
    pub supported: bool,
    pub known_inputs: bool,
    pub shaded_replay: bool,
    pub has_shadows: bool,
    pub has_occlusion: bool,
}

impl<'a> OpaqueStage<'a> {
    pub(super) fn begin<'p>(
        &self,
        encoder: &'p mut wgpu::CommandEncoder,
        size: [u32; 2],
        clear: wgpu::Color,
        depth_load: wgpu::LoadOp<f32>,
        load_shared: bool,
        effects: ScreenSettings,
    ) -> (RecordedRenderPass<'p>, ColorOutput<'a>) {
        let color = self.color;
        let t = &color.targets;
        let view = color.view;
        let discard = t.discard == Some(CaptureDepthPass::Opaque);
        let (mut pass, output) = if let Some(surfaces) = self.surfaces {
            (
                surfaces.begin(encoder, t.depth, clear, t.multisampled, depth_load),
                ColorOutput {
                    hdr: true,
                    screen_reflections: effects.reflection.is_some(),
                    screen_indirect_light: surfaces.indirect,
                    ..color.output
                },
            )
        } else {
            let resolve = color.resolve_opaque(t.defer_sprites);
            let keep_depth =
                color.blend.weighted || t.retain_depth || t.capturing || t.snapshot.is_some();
            let clear =
                (view.inline_origin.is_none() && !self.background.load_color).then_some(clear);
            let pass = viewport_pass(
                encoder,
                t.multisampled.unwrap_or(t.opaque),
                t.multisampled.filter(|_| resolve).map(|_| t.opaque),
                Some(t.depth),
                !discard && keep_depth,
                (clear, depth_load, view.stencil_ops(!load_shared, discard)),
                t.capturing || !view.panels.is_empty() || t.keep_samples,
            );
            (pass, color.output)
        };
        if let Some(origin) = view.inline_origin {
            set_inline_rect(&mut pass, origin, size);
        }
        color.bind(&mut pass, color.globals);
        if !view.offscreen {
            view.prepare(&mut pass);
        }
        (pass, output)
    }

    fn background_first(&self) -> bool {
        let view = self.color.view;
        view.depthless
            || self.background.custom_clear
            || self.has_composites
            || view.offscreen && view.region != CaptureRegion::Full
    }

    /// An ordered sky is a real depth-tested draw at the authored clear
    /// depth. The ordinary sky can also supply the deferred fog background.
    fn draw_sky(
        &self,
        gpu: &mut MeshEncoder<'_>,
        pass: &mut RecordedRenderPass<'_>,
        output: ColorOutput<'_>,
    ) {
        let color = self.color;
        let sky = &self.background;
        let [width, height] = color.view.raster_size.map(|v| v as f32);
        if sky.ordered {
            pass.set_viewport(0., 0., width, height, sky.depth_clear, sky.depth_clear);
        }
        let early = !sky.ordered && (sky.skybox && !sky.fog || sky.fog && self.background_first());
        if early {
            if let Some(group) = sky.sky_group {
                pass.set_bind_group(0, group, &[]);
            }
            if let Some(group) = sky.skybox_bindings {
                pass.set_bind_group(2, group, &[]);
            }
        }
        pass.set_pipeline(gpu.pipelines.skybox(
            gpu.device,
            output,
            !sky.ordered && sky.custom_clear,
            sky.screen_sky,
            sky.ordered.then_some(color.view.pipeline),
        ));
        if !early {
            pass.set_bind_group(0, sky.sky_group.unwrap_or(color.globals), &[]);
            // Meshes use a material at group 1. The sky leaves that slot
            // empty, so the same environment is no longer compatible with
            // the bound layout prefix. Force a fresh bind for group 2.
            pass.set_bind_group(2, None, &[]);
            pass.set_bind_group(2, sky.skybox_bindings.unwrap_or(color.environment), &[]);
        }
        pass.draw(0..3, 0..1);
        if sky.ordered {
            pass.set_viewport(0., 0., width, height, 0., 1.);
        }
        if sky.ordered || sky.sky_group.is_some() {
            pass.set_bind_group(0, color.globals, &[]);
        }
        if sky.ordered || sky.skybox_bindings.is_some() {
            pass.set_bind_group(2, color.environment, &[]);
        }
    }

    pub(super) fn before_meshes(
        &mut self,
        gpu: &mut MeshEncoder<'_>,
        pass: &mut RecordedRenderPass<'_>,
        output: ColorOutput<'_>,
        replays: &[(&extensions::ExtensionMeshDraw, Option<Arc<ColorPlan>>)],
    ) {
        let color = self.color;
        let sky = &self.background;
        if !sky.ordered
            && !sky.load_color
            && (sky.skybox && !sky.fog || sky.fog && self.background_first())
        {
            self.draw_sky(gpu, pass, output);
        }
        if self.has_composites {
            let composites = sky
                .composite
                .into_iter()
                .chain(color.extensions.iter().flat_map(|e| e.replacements()));
            for composite in composites {
                self.composites
                    .draw(gpu.device, pass, composite, output, color.view.clip_offset);
                gpu.stats.scene_capture_composite_draws += 1;
            }
            color.bind(pass, color.globals);
        }
        if color.view.offscreen {
            color.view.prepare(pass);
        }
        if sky.ordered && sky.skybox {
            self.draw_sky(gpu, pass, output);
        }
        if let Some(extensions) = color.extensions.filter(|e| e.has_pre_color()) {
            let single = [output.format()];
            let multiple = self.surfaces.map(|s| s.color_formats());
            extensions.render_pre_color(
                pass,
                (gpu.device, gpu.queue),
                multiple
                    .as_ref()
                    .map_or(single.as_slice(), |formats| formats.as_slice()),
                (output.depth_format(), output.samples()),
            );
            // Extension pipelines can replace bindings and raster state.
            color.view.prepare(pass);
            color.bind(pass, color.globals);
        }
        if !replays.is_empty()
            && let Some(draws) = color.draws
        {
            draws.replays(
                (gpu.meshes, gpu.pipelines),
                (gpu.device, gpu.queue),
                pass,
                gpu.stats,
                (output, replays, color.globals),
                (color.reflections, color.lightmaps),
            );
            pass.set_blend_constant(
                color
                    .view
                    .blend_constant
                    .unwrap_or(wgpu::Color::TRANSPARENT),
            );
        }
        color.models(gpu, pass, output);
    }

    fn preload(
        &self,
        gpu: &mut MeshEncoder<'_>,
        cache: &mut MeshCacheState<'_>,
        opaque_output: ColorOutput<'_>,
        known_inputs: bool,
    ) {
        let color = self.color;
        if color.targets.capturing {
            return;
        }
        let Some(draws) = color.draws else {
            return;
        };
        #[cfg(any(
            target_os = "ios",
            target_os = "windows",
            all(test, not(target_arch = "wasm32"))
        ))]
        if let Some(batch) = cache.first_draw.as_deref_mut()
            && (!color.view.offscreen || cfg!(target_os = "windows") && known_inputs)
            && gpu.pipelines.capture_augment.is_none()
            && gpu.pipelines.capture_shader_constants.is_empty()
            && color.lightmaps.is_none()
            && batch.launch(
                gpu.device,
                gpu.queue,
                gpu.meshes,
                draws,
                opaque_output,
                color.view.offscreen,
            )
            && !color.view.offscreen
            && let Some(planner) = cache.planner.as_deref_mut()
        {
            // First-view jobs already use the exact visible variants.
            planner.preload = false;
        }
        if let Some(planner) = cache.planner.as_deref_mut()
            && color.output.receiver.taps != 0
            && planner.preload
            && known_inputs
            && opaque_output.capture_geometry.is_none()
            && opaque_output.raster == RasterMode::Fill
        {
            planner.preload = false;
            render_world::prepare_resident(
                gpu.device,
                gpu.meshes,
                gpu.pipelines,
                draws,
                opaque_output,
            );
        }
    }

    fn finish_background(
        &mut self,
        gpu: &mut MeshEncoder<'_>,
        pass: &mut RecordedRenderPass<'_>,
        output: ColorOutput<'_>,
    ) {
        let sky = &self.background;
        if !sky.ordered && !sky.load_color && sky.fog && !self.background_first() {
            self.draw_sky(gpu, pass, output);
        }
        if let Some(style) = sky.ground_grid
            && self
                .grid
                .get_or_insert_with(|| grid::GridPass::new(gpu.device))
                .draw(
                    gpu.device,
                    pass,
                    *self.color.view.raster_camera,
                    output,
                    style,
                )
        {
            gpu.stats.ground_grid_draws += 1;
            self.color.bind(pass, self.color.globals);
        }
    }

    pub(super) fn record_meshes(
        &mut self,
        gpu: &mut MeshEncoder<'_>,
        pass: &mut RecordedRenderPass<'_>,
        opaque_output: ColorOutput<'_>,
        cache: &mut MeshCacheState<'_>,
        particles: &mut ParticlePipelines,
        replay: Replay,
    ) {
        self.preload(gpu, cache, opaque_output, replay.known_inputs);
        let color = self.color;
        let view = color.view;
        let mesh_pass = mesh_pass::MeshPass {
            bundle: MeshBundlePass {
                builds: cache.builds,
                device: gpu.device,
                bindings: (color.globals, color.environment),
                output: opaque_output,
                frame: gpu.meshes.frame,
            },
            queue: gpu.queue,
            output: color.output,
            camera: view.camera,
            raster_camera: view.raster_camera,
            reflections: color.reflections,
            lightmaps: color.lightmaps,
        };
        let transparent_draw = if !view.depthless
            && let Some(draws) = color.draws
        {
            let standalone = replay.supported
                && !view.offscreen
                && view.inline_origin.is_none()
                && self.surfaces.is_none()
                && !color.targets.capturing
                && color.extensions.is_none()
                && view.panels.is_empty()
                && !self.background.skybox
                && !self.background.fog
                && color.sprites.batches.models.is_empty();
            mesh_pass.opaque(
                pass,
                draws,
                (gpu.meshes, gpu.pipelines),
                cache.opaque,
                gpu.stats,
                mesh_pass::ReplayPolicy {
                    standalone,
                    shaded_replay: replay.shaded_replay,
                    has_shadows: replay.has_shadows,
                    has_occlusion: replay.has_occlusion,
                    sorted_without_grid: color.blend.sorted_meshes
                        && self.background.ground_grid.is_none(),
                },
            )
        } else {
            Some(mesh_pass::TransparentDraw::default())
        };
        self.finish_background(gpu, pass, opaque_output);
        if view.depthless
            && let Some(draws) = color.draws
        {
            draws.paint_sorted_batches(
                (gpu.meshes, gpu.pipelines),
                (gpu.device, gpu.queue),
                pass,
                gpu.stats,
                (
                    color.output,
                    view.camera,
                    color.reflections,
                    color.lightmaps,
                ),
                draws.painter_batches(view.camera),
            );
        }
        if !color.targets.capturing && self.surfaces.is_none() && view.panels.is_empty() {
            if color.blend.sorted_meshes
                && let Some(draws) = color.draws
                && let Some(transparent) = transparent_draw
            {
                mesh_pass.transparent(
                    pass,
                    draws,
                    (gpu.meshes, gpu.pipelines),
                    cache.transparent,
                    gpu.stats,
                    transparent,
                );
            }
            color.direct_models(gpu, pass, color.globals);
            if !color.targets.defer_sprites {
                color.sprites.draw(particles, gpu.device, pass, false, None);
            }
        }
    }
}
