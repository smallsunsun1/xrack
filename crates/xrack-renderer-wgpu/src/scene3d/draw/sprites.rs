//! Reflections reuse their viewport's particle uploads. New batches and
//! sampling statistics belong only to the viewport that prepared them.
use super::*;
use std::time::Duration;

pub(super) struct ParticleSample<'a> {
    pub draw: Option<&'a ParticleDraw<'a>>,
    pub selection: Option<&'a SceneGeometry>,
    pub elapsed: Option<Duration>,
    pub shadows: bool,
    pub camera: SceneCamera,
    pub weighted: bool,
    pub weight_scale: f32,
}

impl ParticleSample<'_> {
    pub(super) fn prepare(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        pipelines: &mut ParticlePipelines,
        stats: &mut SceneDrawStats,
        collector: &mut viewport_statistics::ViewportCollector,
    ) -> (ParticleBatches, Option<wgpu::Buffer>) {
        let view = self
            .draw
            .filter(|draw| draw.needs_view(self.weighted))
            .map(|_| pipelines.view(ctx.device, self.camera, self.weight_scale));
        stats.particle_view_uploads = pipelines.view_uploads();
        let Some(draw) = self.draw else {
            return (ParticleBatches::default(), view);
        };
        let particle_sampling = self.elapsed;
        let particle_prepare_start = particle_sampling.map(|_| std::time::Instant::now());
        let batches = pipelines.prepare(
            draw,
            (ctx.device, queue, ctx.encoder),
            (self.camera.layer_mask(), view.as_ref(), self.selection),
            (self.weighted, self.shadows),
        );

        let submitted = record_counts(&batches, pipelines, stats);
        if let Some((sampling, start)) = particle_sampling.zip(particle_prepare_start)
            && let Some(stats) = collector.particles.as_mut()
        {
            stats.candidates = draw.candidates;
            stats.submitted = submitted;
            stats.cpu_prepare_micros =
                u64::try_from((sampling + start.elapsed()).as_micros()).unwrap_or(u64::MAX);
        }

        (batches, view)
    }
}

fn record_counts(
    batches: &ParticleBatches,
    pipelines: &ParticlePipelines,
    stats: &mut SceneDrawStats,
) -> u32 {
    stats.particle_draws += (batches.direct.len() + batches.weighted.len()) as u64;
    let sprites = batches
        .direct
        .iter()
        .chain(&batches.weighted)
        .map(|batch| batch.instances)
        .sum::<u32>();
    stats.particle_instances += u64::from(sprites);
    stats.particle_sort_dispatches = pipelines.sort_dispatches();
    stats.particle_texture_uploads = pipelines.texture_uploads();
    stats.particle_lighting_uploads = pipelines.lighting_uploads();
    (
        stats.particle_trail_dispatches,
        stats.particle_trail_allocations,
    ) = pipelines.trail_work();
    stats.particle_mesh_uploads = pipelines.mesh_uploads();
    stats.particle_track_uploads = pipelines.track_uploads();
    stats.particle_affector_uploads = pipelines.affector_uploads();
    stats.particle_trail_segments += batches
        .direct
        .iter()
        .chain(&batches.weighted)
        .map(|batch| batch.trail_segments())
        .sum::<u64>();
    let models = batches.models.iter().map(|batch| batch.count).sum::<u32>();
    stats.particle_model_instances += u64::from(models);

    sprites + models
}

/// Direct sprites contribute to display-space HDR and bloom. Their motion
/// must not be reconstructed using the velocity of the opaque surface behind
/// them. Use the unjittered camera, with the offset applied to depth only.
pub(super) struct Overlay<'a> {
    pub sample: ParticleSample<'a>,
    pub output: ColorOutput<'a>,
}

impl Overlay<'_> {
    pub(super) fn record(
        self,
        renderer: &mut SceneRenderer,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        color: &wgpu::TextureView,
        depth: &FocusDepth,
        jitter: [f32; 2],
    ) {
        let (batches, view) = self.sample.prepare(
            ctx,
            queue,
            &mut renderer.particles,
            &mut renderer.stats,
            &mut renderer.viewport_collector,
        );
        debug_assert!(batches.models.is_empty() && batches.weighted.is_empty());
        let Some(view) = view.filter(|_| !batches.direct.is_empty()) else {
            return;
        };
        let output = ColorOutput {
            sample_count: multisampling::SampleCount::Single,
            hdr: true,
            format_override: None,
            ..self.output
        };
        let read =
            particles::DisplayDepth::new(ctx.device, depth, ctx.size, jitter, output.reverse_depth);
        let mut pass = crate::viewport_gpu_timing::render_pass(
            ctx.encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack reconstructed sprites"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        renderer.particles.draw(
            ctx.device,
            &mut pass,
            &batches.direct,
            output,
            (false, None),
            (
                &view,
                batches.affectors.as_ref(),
                None,
                !self.sample.camera.sections().is_empty(),
                Some(&read),
            ),
        );
    }
}
