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
    trace: Option<crate::rdg::WindowReceipt>,
    timing: timing::Snapshot,
    plan: crate::rdg::PreparedSubmission,
    rounded: Option<CanvasPacket>,
    source: Option<CoverageDraw>,
    opacity: Option<CanvasPacket>,
    packets: Vec<crate::viewport_gpu_timing::deferred::Packet>,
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
    /// The verified command and resource order for the next window handoff.
    /// The returned layout owns no drawable or per-frame device handles.
    pub fn pending_window_graph(&self) -> Option<&crate::rdg::Plan> {
        self.window_commands.as_ref()?.plan.planned()
    }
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
        let (scene, display, recorded, packets) = self.custom_encoder.handoff();
        if let Some(encoder) = scene.as_ref() {
            self.scene3d.finish_uploads(encoder);
        }
        let coverage = self.images.prepare_coverage();
        self.canvas.renderer_mut().arm_window_flush();
        let inline = self.canvas.flush_to_output(target);
        debug_assert!(inline.is_none());
        let canvas = self.canvas.renderer_mut().take_window_packet();
        let resolve = self.viewport_gpu_timing.take_ui_resolve();
        let scene_shape = crate::rdg::WindowShape::describe(
            target,
            display.as_ref(),
            &recorded,
            &self.window_passes,
            [rounded.as_ref(), opacity.as_ref(), canvas.as_ref()]
                .map(|p| p.map(CanvasPacket::attachments)),
            [
                source.as_ref().map(CoverageDraw::target),
                coverage.as_ref().map(CoverageDraw::target),
            ],
            None,
        )
        .map(|shape| shape.with_packets(packets.len()));
        let mut plan = self.submissions.prepare(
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
            scene_shape,
        );
        let prefix = self.scene3d.reconstruction.take_prefix();
        plan.scene_position(Stage::Scene, prefix.is_some());
        if prefix.is_none() {
            plan.enable_queue(&self.compute, &self.scene_queue);
        }
        #[cfg(xrg_live)]
        if let Some(controller) = self.scene3d.frame_controller.as_mut() {
            controller.submission(plan.mask, true);
        }
        self.window_commands = Some(Box::new(WindowJob {
            trace: crate::rdg::window_receipt(),
            plan,
            timing: timing::snapshot(),
            rounded,
            source,
            opacity,
            scene,
            packets,
            prefix,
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
        mut self,
        backend: &mut RenderBackend,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        transfer: Option<super::window_damage::WindowTransfer>,
        submit: impl FnOnce(Submission, crate::rdg::PreparedSubmission) -> T,
    ) -> T {
        let _scope = self.timing.enter();
        let work = || {
            let trace = crate::rdg::capturing()
                .then(|| crate::rdg::RecordingTimeline::new(std::time::Instant::now(), 9))
                .flatten();
            let measure = |i| trace.as_ref().map(|t| t.begin(i));
            let coverage = self.coverage.map(|p| {
                let _time = measure(0);
                crate::rdg::start_coverage(
                    p,
                    device,
                    queue,
                    self.scene.is_some() || self.canvas.is_some(),
                    &self.plan,
                )
            });
            let rounded = self.rounded.and_then(|p| {
                let _time = measure(1);
                backend.encode(p)
            });
            let source = self.source.map(|p| {
                let _time = measure(2);
                p.encode(device, queue)
            });
            let opacity = self.opacity.and_then(|p| {
                let _time = measure(3);
                backend.encode(p)
            });
            let (scene, chunks) = {
                let _time =
                    (self.scene.is_some() || self.display.is_some() || !self.passes.is_empty())
                        .then(|| measure(4));
                let before = self.plan.record_scene(self.packets);
                let (scene, chunks) =
                    self.plan
                        .record_window(device, self.scene, self.display, self.passes);
                if before.is_empty() {
                    (scene, chunks)
                } else {
                    let mut commands = before.into_iter().chain(scene).chain(chunks);
                    (commands.next(), commands.collect())
                }
            };
            let canvas = self.canvas.and_then(|p| {
                let _time = measure(5);
                backend.encode(p)
            });
            let coverage = coverage.map(|p| {
                let _time = measure(6);
                p.finish()
            });
            let transfer = transfer
                .map(|t| {
                    let _time = measure(7);
                    t.encode(device, queue)
                })
                .or(self.transfer);
            let mut resolve = None;
            if let Some(queries) = self.resolve {
                let _time = measure(8);
                queries.encode(device, &mut resolve);
            }
            let batch = Submission::default()
                .set(Stage::Rounded, rounded)
                .set(Stage::OpacitySource, source)
                .set(Stage::Opacity, opacity)
                .set(Stage::Scene, scene)
                .with_prefix(Stage::Scene, self.prefix)
                .append(Stage::Scene, chunks)
                .set(Stage::Coverage, coverage)
                .set(Stage::Canvas, canvas)
                .set(Stage::Transfer, transfer)
                .set(Stage::Readback, resolve.map(wgpu::CommandEncoder::finish));
            if let Some(trace) = trace {
                trace.report(
                    "recording",
                    "window stages",
                    |i| [i, i + 1],
                    &[
                        "Coverage setup",
                        "Rounded masks",
                        "Opacity inputs",
                        "Opacity",
                        "Scene",
                        "Canvas",
                        "Coverage join",
                        "Transfer",
                        "Resolve",
                    ],
                );
            }
            submit(batch, self.plan)
        };
        let result = match self.trace {
            Some(receipt) => receipt.record(work),
            None => work(),
        };
        if let Some(done) = self.retire {
            queue.on_submitted_work_done(move || done.store(true, Ordering::Release));
        }
        result
    }
}
