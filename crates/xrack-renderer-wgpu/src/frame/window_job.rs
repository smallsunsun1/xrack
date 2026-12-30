//! Immutable handoff for a window. All painter targets are captured before
//! the next GUI tick. The worker schedules and encodes their passes, then
//! submits producers, consumers, transfers and timestamp readback together.
use super::viewport_gpu_timing::Resolve;
use crate::{
    Renderer,
    image::image_coverage::CoverageDraw,
    render_graph::{Stage, Submission},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use xrack_painter::renderer::{CanvasPacket, RenderBackend, timing};

pub(crate) struct WindowJob {
    timing: timing::Snapshot,
    plan: crate::rdg::PreparedSubmission,
    rounded: Option<CanvasPacket>,
    source: Option<CoverageDraw>,
    opacity: Option<CanvasPacket>,
    scene: Option<wgpu::CommandEncoder>,
    prefix: Option<Box<[wgpu::CommandBuffer; 2]>>,
    display: Option<crate::scene3d::DisplayDraw>,
    passes: Vec<super::composition::Pass>,
    coverage: Option<CoverageDraw>,
    canvas: Option<CanvasPacket>,
    transfer: Option<wgpu::CommandBuffer>,
    resolve: Option<Resolve>,
    pub(crate) retire: Option<Arc<AtomicBool>>,
}

impl Renderer {
    pub(crate) fn capture_window_job(
        &mut self,
        target: &wgpu::Texture,
        transfer: Option<wgpu::CommandBuffer>,
    ) {
        xrack_runtime::update_profile::submit_gpu();
        if transfer.is_some() || self.window_transfer.is_some() {
            xrack_runtime::update_profile::transfer_window_image();
        }
        let rounded = self
            .rectangle_batches
            .take_rounded_packet(self.canvas.renderer());
        let (source, opacity) = self.take_opacity_packet();
        let (scene, display) = self.custom_encoder.handoff();
        if let Some(encoder) = scene.as_ref() {
            self.scene3d.finish_uploads(encoder);
        }
        let coverage = self.images.prepare_coverage();
        self.canvas.renderer_mut().arm_window_flush();
        let inline = self.canvas.flush_to_output(target);
        debug_assert!(inline.is_none());
        let canvas = self.canvas.renderer_mut().take_window_packet();
        let resolve = self.viewport_gpu_timing.take_ui_resolve();
        let plan = self.submissions.prepare(
            &[
                (Stage::Rounded, rounded.is_some()),
                (Stage::OpacitySource, source.is_some()),
                (Stage::Opacity, opacity.is_some()),
                (
                    Stage::Scene,
                    scene.is_some() || !self.window_passes.is_empty(),
                ),
                (Stage::Coverage, coverage.is_some()),
                (Stage::Canvas, canvas.is_some()),
                (
                    Stage::Transfer,
                    transfer.is_some() || self.window_transfer.is_some(),
                ),
                (Stage::Readback, resolve.is_some()),
            ],
            crate::rdg::Attachments {
                canvas: Some(crate::rdg::Kind::attachment(target)),
                transfer: self
                    .window_transfer
                    .as_ref()
                    .and_then(|job| job.output())
                    .filter(|t| *t != target)
                    .map(|t| {
                        (
                            crate::rdg::Kind::attachment(t),
                            t.usage().contains(wgpu::TextureUsages::COPY_DST),
                        )
                    }),
                display: display
                    .as_ref()
                    .map(|draw| crate::rdg::Kind::attachment(draw.output())),
                same_target: display.as_ref().is_some_and(|draw| draw.output() == target),
                opacity: source.as_ref().map(CoverageDraw::atlas),
                coverage: coverage.as_ref().map(CoverageDraw::atlas),
            },
            true,
        );
        #[cfg(xrg_live)]
        if let Some(controller) = self.scene3d.frame_controller.as_mut() {
            controller.submission(plan.mask, true);
        }
        self.window_commands = Some(Box::new(WindowJob {
            plan,
            timing: timing::snapshot(),
            rounded,
            source,
            opacity,
            scene,
            prefix: self.scene3d.reconstruction.take_prefix(),
            display,
            passes: std::mem::take(&mut self.window_passes),
            coverage,
            canvas,
            transfer,
            resolve,
            retire: None,
        }));
    }
}

impl WindowJob {
    #[cfg(test)]
    pub(crate) fn has_display(&self) -> bool {
        self.display.is_some()
    }

    pub(crate) fn submit<T>(
        self,
        backend: &mut RenderBackend,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        transfer: Option<super::window_damage::WindowTransfer>,
        submit: impl FnOnce(Submission, crate::rdg::PreparedSubmission) -> T,
    ) -> T {
        let _scope = self.timing.enter();
        let coverage = self.coverage.map(|p| {
            crate::rdg::start_coverage(
                p,
                device,
                queue,
                self.scene.is_some() || self.canvas.is_some(),
                &self.plan,
            )
        });
        let rounded = self.rounded.and_then(|p| backend.encode(p));
        let source = self.source.map(|p| p.encode(device, queue));
        let opacity = self.opacity.and_then(|p| backend.encode(p));
        let mut scene = self.scene;
        if let (Some(encoder), Some(draw)) = (&mut scene, self.display) {
            draw.encode(encoder);
        }
        for pass in self.passes {
            pass.encode(
                device,
                scene.get_or_insert_with(|| device.create_command_encoder(&Default::default())),
            );
        }
        let scene = scene.map(wgpu::CommandEncoder::finish);
        let canvas = self.canvas.and_then(|p| backend.encode(p));
        let coverage = coverage.map(|p| p.finish());
        let transfer = transfer.map(|t| t.encode(device, queue)).or(self.transfer);
        let mut resolve = None;
        if let Some(queries) = self.resolve {
            queries.encode(device, &mut resolve);
        }
        let batch = Submission::default()
            .set(Stage::Rounded, rounded)
            .set(Stage::OpacitySource, source)
            .set(Stage::Opacity, opacity)
            .set(Stage::Scene, scene)
            .with_prefix(Stage::Scene, self.prefix)
            .set(Stage::Coverage, coverage)
            .set(Stage::Canvas, canvas)
            .set(Stage::Transfer, transfer)
            .set(Stage::Readback, resolve.map(wgpu::CommandEncoder::finish));
        let result = submit(batch, self.plan);
        if let Some(done) = self.retire {
            queue.on_submitted_work_done(move || done.store(true, Ordering::Release));
        }
        result
    }
}
