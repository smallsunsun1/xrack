//! Opt-in presentation feedback from the drawable actually submitted to Metal.
use objc2::{msg_send, rc::Retained, runtime::AnyObject};
use std::{
    rc::{Rc, Weak},
    time::Instant,
};
use wgpu::hal::{api::Metal, metal};
use xrack_runtime::{
    Node, PresentationCadenceFeedback, PresentationFeedback, action_trace::PresentedFrameTiming,
    ui_trace,
};

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    fn CACurrentMediaTime() -> f64;
}

pub(crate) fn configured_frame_latency() -> Option<u32> {
    match std::env::var("XRACK_METAL_FRAME_LATENCY").ok().as_deref() {
        Some("1") => Some(1),
        Some("2") => Some(2),
        _ => None,
    }
}

fn gpu_probe(texture: &wgpu::Texture, enabled: bool) -> Option<u64> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static FRAME: AtomicU64 = AtomicU64::new(1);
    (enabled && texture.usage().contains(wgpu::TextureUsages::COPY_SRC))
        .then(|| FRAME.fetch_add(1, Ordering::Relaxed))
}

fn encode_probe(
    encoder: &mut metal::CommandEncoder,
    texture: &wgpu::Texture,
    scratch: &wgpu::Buffer,
) -> bool {
    use wgpu::hal::{
        BufferTextureCopy, CommandEncoder, CopyExtent, FormatAspects, TextureCopyBase,
    };
    // The opt-in drawable supports readback. A one-pixel copy creates a GPU
    // dependency on the actual window draw. The completion handler owns clones
    // of both allocations until the raw encoder finishes with them.
    unsafe {
        let (Some(source), Some(destination)) =
            (texture.as_hal::<Metal>(), scratch.as_hal::<Metal>())
        else {
            return false;
        };
        encoder.copy_texture_to_buffer(
            &source,
            wgpu::TextureUses::COPY_SRC,
            &destination,
            std::iter::once(BufferTextureCopy {
                texture_base: TextureCopyBase {
                    mip_level: 0,
                    array_layer: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: FormatAspects::COLOR,
                },
                size: CopyExtent {
                    width: 1,
                    height: 1,
                    depth: 1,
                },
                buffer_layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
                    rows_per_image: Some(1),
                },
            }),
        );
    }
    true
}

#[derive(Clone, Copy)]
pub(crate) struct TimerStamp {
    sequence: u64,
    started: Instant,
}

#[derive(Default)]
pub(crate) struct TimerPresentation {
    sequence: u64,
    pending: Option<(Weak<Node>, TimerStamp)>,
}

impl TimerPresentation {
    pub(crate) fn delivered(&mut self, started: Instant, previous: &Node, scene: &Rc<Node>) {
        self.sequence += 1;
        ui_trace::timer_delivered_for_presentation(self.sequence);
        // An unchanged snapshot cannot present this timer. Keep the stamp for
        // the existing snapshot if its drawable still needs to be submitted.
        if !std::ptr::eq(previous, scene.as_ref()) {
            self.pending = Some((
                Rc::downgrade(scene),
                TimerStamp {
                    sequence: self.sequence,
                    started,
                },
            ));
        }
    }

    pub(crate) fn stamp(&self, scene: &Rc<Node>) -> Option<TimerStamp> {
        let (owner, stamp) = self.pending.as_ref()?;
        std::ptr::eq(owner.as_ptr(), Rc::as_ptr(scene)).then_some(*stamp)
    }
}

pub(crate) struct Frame {
    pub(crate) texture: wgpu::Texture,
    drawable: Retained<AnyObject>,
    acquire_us: Option<u64>,
    gpu_probe: bool,
}

pub(crate) fn acquire(
    surface: &wgpu::Surface<'_>,
    device: &wgpu::Device,
    gpu_probe: bool,
) -> Option<Frame> {
    let config = surface.get_configuration()?;
    // Only borrow the layer from the matching backend. We acquire a drawable
    // instead of calling Surface::get_current_texture for this frame.
    let surface = unsafe { surface.as_hal::<Metal>() }?;
    let layer = surface.render_layer().lock();
    // Transactional layers use a different present scheduling contract.
    if layer.presentsWithTransaction() {
        return None;
    }
    let acquiring = gpu_probe.then(Instant::now);
    let drawable: Option<Retained<AnyObject>> = unsafe { msg_send![&**layer, nextDrawable] };
    let acquire_us = acquiring.map(|start| start.elapsed().as_micros() as u64);
    let drawable = drawable?;
    drop(layer);
    drop(surface);
    let raw: Retained<_> = unsafe { msg_send![&*drawable, texture] };
    let width: usize = unsafe { msg_send![&*raw, width] };
    let height: usize = unsafe { msg_send![&*raw, height] };
    if width != config.width as usize || height != config.height as usize {
        return None;
    }
    let raw_type = unsafe { msg_send![&*raw, textureType] };
    let size = wgpu::Extent3d {
        width: config.width,
        height: config.height,
        depth_or_array_layers: 1,
    };
    // The retained drawable's texture belongs to the configured surface's
    // device and has the verified extent and matching swapchain format.
    let raw = unsafe {
        metal::Device::texture_from_raw(raw, config.format, raw_type, 1, 1, size.into(), None)
    };
    let texture = unsafe {
        device.create_texture_from_hal::<Metal>(
            raw,
            &wgpu::TextureDescriptor {
                label: Some("XRack Metal drawable with presentation feedback"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: config.format,
                usage: config.usage,
                view_formats: &[],
            },
            wgpu::TextureUses::UNINITIALIZED,
        )
    };
    Some(Frame {
        texture,
        drawable,
        acquire_us,
        gpu_probe,
    })
}

impl Frame {
    pub(crate) fn present(
        self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (feedback, cadence): (Option<PresentationFeedback>, PresentationCadenceFeedback),
        timeline: Option<PresentedFrameTiming>,
        input: Option<Instant>,
        timer: Option<TimerStamp>,
        pending: Option<(super::game_pacing::Ticket, super::WindowEvents, u16)>,
    ) -> Result<(), String> {
        // Both clocks are sampled together on the UI thread. The callback
        // contains only Send data and never accesses live UI state.
        let now = unsafe { CACurrentMediaTime() };
        let timeline = timeline.map(|capture| {
            let anchor = capture.time_at(Instant::now());
            (capture, anchor)
        });
        let input = input.map(|input| now - input.elapsed().as_secs_f64());
        let timer =
            timer.map(|stamp| (stamp.sequence, now - stamp.started.elapsed().as_secs_f64()));
        let extent = [self.texture.width(), self.texture.height()];
        let gpu_frame = gpu_probe(&self.texture, self.gpu_probe);
        if let Some((frame, elapsed)) = gpu_frame.zip(self.acquire_us) {
            eprintln!("xrack_metal event=acquire frame={frame} elapsed_us={elapsed}");
        }
        let handler = block2::RcBlock::new(move |drawable: *mut AnyObject| {
            let Some(drawable) = (unsafe { drawable.as_ref() }) else {
                return;
            };
            let presented: f64 = unsafe { msg_send![drawable, presentedTime] };
            if presented > 0.0 && presented.is_finite() {
                let latency = input
                    .filter(|input| presented >= *input)
                    .map(|input| ((presented - input) * 1_000_000.0) as u64);
                let host_micros = (presented * 1_000_000.0) as u64;
                if let Some(frame) = gpu_frame {
                    eprintln!("xrack_metal event=presented frame={frame} time_us={host_micros}");
                }
                cadence.record(host_micros);
                if let Some((capture, anchor)) = &timeline {
                    let delta = ((presented - now) * 1_000_000.0).round();
                    if delta >= 0.0 {
                        capture.record(anchor.saturating_add(delta as u64));
                    }
                }
                if let Some(feedback) = &feedback {
                    feedback.record(host_micros, latency);
                }
                ui_trace::frame_presented_with_extent(host_micros, latency, extent);
                if let Some((sequence, started)) = timer {
                    ui_trace::timer_frame_presented(
                        sequence,
                        (started * 1_000_000.0) as u64,
                        host_micros,
                    );
                }
            }
        });
        unsafe {
            let _: () = msg_send![&*self.drawable, addPresentedHandler: &*handler];
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("XRack Metal presentation"),
        });
        let probe_buffer = gpu_frame.map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRack GPU completion probe"),
                size: u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
                usage: wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        // The encoder stays owned by wgpu. Attaching a drawable presentation
        // to the raw buffer does not end or commit the encoder.
        let scheduled = unsafe {
            encoder.as_hal_mut::<Metal, _, _>(|encoder| {
                let Some(encoder) = encoder else { return false };
                let recorded = probe_buffer.as_ref().is_some_and(|scratch| {
                    encode_probe(encoder, &self.texture, scratch)
                });
                let Some(buffer) = encoder.raw_command_buffer() else { return false };
                if recorded && let Some((frame, scratch)) = gpu_frame.zip(probe_buffer) {
                    let texture = self.texture.clone();
                    let completed = block2::RcBlock::new(move |command: *mut AnyObject| {
                        let _keep_resources = (&texture, &scratch);
                        let Some(command) = command.as_ref() else { return };
                        let start: f64 = msg_send![command, GPUStartTime];
                        let end: f64 = msg_send![command, GPUEndTime];
                        if start > 0.0 && end >= start && end.is_finite() {
                            let start = (start * 1_000_000.0) as u64;
                            let end = (end * 1_000_000.0) as u64;
                            eprintln!("xrack_metal event=gpu_marker frame={frame} start_us={start} end_us={end}");
                        }
                    });
                    let _: () = msg_send![buffer, addCompletedHandler: &*completed];
                }
                // Free the CPU/GPU slot when this ordered submission completes.
                // The drawable's presentedTime remains the display timestamp.
                if let Some((ticket, events, rate)) = pending {
                    let retired = block2::RcBlock::new(move |_: *mut AnyObject| {
                        if ticket.complete() {
                            events.post(super::UserEvent::FrameRetired);
                        }
                    });
                    let _: () = msg_send![buffer, addCompletedHandler: &*retired];
                    // Align common divisors of 60 Hz with actual presentation,
                    // so fluctuating render cost cannot create back-to-back
                    // short frames followed by a missed display interval.
                    if rate > 0 && 60u16.is_multiple_of(rate) && objc2::available!(macos = 10.15.4) {
                        let interval = 1.0 / f64::from(rate);
                        let _: () = msg_send![buffer, presentDrawable: &*self.drawable afterMinimumDuration: interval];
                        return true;
                    }
                }
                let _: () = msg_send![buffer, presentDrawable: &*self.drawable];
                true
            })
        };
        if !scheduled {
            return Err("could not schedule Metal presentation".into());
        }
        // wgpu records typed markers for the trace and encodes presentation
        // through the HAL. Each command encoder uses exactly one of those APIs.
        let marker = std::env::var_os("XRACK_GPU_TRACE_DIR").map(|_| {
            let mut marker = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("XRack Metal presentation trace marker"),
            });
            marker.insert_debug_marker("XRack Metal presentation");
            marker.finish()
        });
        if let Some(frame) = gpu_frame {
            let host = (unsafe { CACurrentMediaTime() } * 1_000_000.0) as u64;
            eprintln!("xrack_metal event=submit frame={frame} time_us={host}");
        }
        queue.submit(marker.into_iter().chain([encoder.finish()]));
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn timer_stamp_only_follows_its_updated_scene() {
    let previous = Rc::new(Node::new(xrack_runtime::ItemKind::Window, None));
    let updated = Rc::new(Node::new(xrack_runtime::ItemKind::Window, None));
    let time = Instant::now();
    let mut timing = TimerPresentation::default();
    timing.delivered(time, &previous, &previous);
    assert!(timing.stamp(&previous).is_none());
    timing.delivered(time, &previous, &updated);
    assert!(timing.stamp(&previous).is_none());
    assert_eq!(timing.stamp(&updated).map(|stamp| stamp.sequence), Some(2));
    timing.delivered(time, &updated, &updated);
    assert_eq!(timing.stamp(&updated).map(|stamp| stamp.sequence), Some(2));
}
