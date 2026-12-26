//! Opt-in presentation feedback from the drawable actually submitted to Metal.
use objc2::{msg_send, rc::Retained, runtime::AnyObject};
use std::{
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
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

pub(crate) fn frame_latency(game: Option<u32>, override_value: Option<&str>) -> u32 {
    match override_value {
        Some("1") => 1,
        Some("2") => 2,
        // Ordinary UI uses two drawables. Preserve the game's explicit
        // pacing contract, including overlap for uncapped simulations.
        _ => game.unwrap_or(1),
    }
}

// Dedicated drawable and presentation workers are in the critical path
// of the same interaction as the main thread. Leave app executors alone.
pub(crate) fn configure_display_worker() {
    std::thread_local! {
        static INITIALIZED: () = {
            unsafe extern "C" {
                fn pthread_set_qos_class_self_np(class: u32, relative_priority: i32) -> i32;
            }
            const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
            // SAFETY: Darwin pthread/qos.h, valid class and neutral offset.
            // The call affects only this worker. Denial keeps system defaults.
            let _ = unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
        };
    }
    INITIALIZED.with(|_| {});
}

#[test]
fn metal_latency_keeps_game_policy_and_explicit_overrides() {
    assert_eq!(frame_latency(None, None), 1);
    assert_eq!(frame_latency(Some(2), None), 2);
    assert_eq!(frame_latency(Some(2), Some("1")), 1);
    assert_eq!(frame_latency(None, Some("2")), 2);
    assert_eq!(frame_latency(Some(2), Some("0")), 2);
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
    pub(crate) acquire_us: u64,
    gpu_probe: bool,
}

// A retained CAMetalDrawable and its device texture may move between
// threads, just as in wgpu-hal's Metal SurfaceTexture. The acquisition
// worker and window presenter use this envelope. It never contains a view, window,
// layer or UI callback, and only one thread owns the drawable at a time.
pub(crate) struct Acquired(Frame);

impl Acquired {
    pub(crate) fn take(self) -> Frame {
        self.0
    }
}

impl Frame {
    pub(crate) fn transfer(self) -> Acquired {
        Acquired(self)
    }
}
// SAFETY: Frame.drawable comes exclusively from CAMetalLayer.nextDrawable.
// Retain/release and transfer to the submitting thread are thread safe.
unsafe impl Send for Acquired {}

// Only queue a wake if preparation finished before nextDrawable. The
// completion and the park operation are linearized by a single atomic.
#[derive(Default)]
pub(crate) struct DrawableSignal(AtomicU8);
impl DrawableSignal {
    const WAITING: u8 = 1;
    const DONE: u8 = 2;
    fn park(&self) -> bool {
        self.0
            .compare_exchange(0, Self::WAITING, Ordering::AcqRel, Ordering::Acquire)
            != Err(Self::DONE)
    }
    fn complete(&self) -> bool {
        self.0.swap(Self::DONE, Ordering::AcqRel) == Self::WAITING
    }
}

struct Notify(Arc<DrawableSignal>, super::WindowEvents);
impl Drop for Notify {
    fn drop(&mut self) {
        if self.0.complete() {
            self.1.post(super::UserEvent::DrawableReady(self.0.clone()));
        }
    }
}

pub(crate) struct Waiting {
    pub(crate) task: Pending,
    pub(crate) sampled: bool,
    pub(crate) since: Instant,
}

fn acquisition_pool() -> Option<&'static tokio::runtime::Runtime> {
    static POOL: std::sync::OnceLock<Option<tokio::runtime::Runtime>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        tokio::runtime::Builder::new_current_thread()
            .thread_name("xrack-drawable")
            .on_thread_start(configure_display_worker)
            .max_blocking_threads(2)
            .build()
            .ok()
    })
    .as_ref()
}

enum UiTexture {
    Metal(Option<Acquired>),
    Surface(wgpu::CurrentSurfaceTexture),
}

/// One outstanding request per ordinary desktop window. A wake only
/// carries a signal. The UI thread retains exclusive access to the scene.
pub(crate) struct UiAcquire {
    source: Arc<wgpu::Surface<'static>>,
    signal: Arc<DrawableSignal>,
    since: Instant,
    result: std::sync::mpsc::Receiver<(UiTexture, u64)>,
}

impl UiAcquire {
    pub(crate) fn start(
        surface: &Arc<wgpu::Surface<'static>>,
        device: &wgpu::Device,
        presentation: super::PresentationProfile,
        events: super::WindowEvents,
    ) -> Option<Self> {
        let runtime = acquisition_pool()?;
        let source = surface.clone();
        let device = device.clone();
        let signal = Arc::new(DrawableSignal::default());
        let notify = Notify(signal.clone(), events);
        let (tx, result) = std::sync::mpsc::sync_channel(1);
        let since = Instant::now();
        runtime.spawn_blocking(move || {
            let _notify = notify;
            let start = Instant::now();
            let texture = objc2::rc::autoreleasepool(|_| match presentation {
                super::PresentationProfile::Disabled => {
                    UiTexture::Surface(source.get_current_texture())
                }
                mode => UiTexture::Metal(
                    acquire(
                        &source,
                        &device,
                        mode == super::PresentationProfile::PresentedAndGpu,
                    )
                    .map(Acquired),
                ),
            });
            let _ = tx.send((texture, start.elapsed().as_micros() as u64));
        });
        Some(Self {
            source: surface.clone(),
            signal,
            since,
            result,
        })
    }

    pub(crate) fn matches(&self, signal: &Arc<DrawableSignal>) -> bool {
        Arc::ptr_eq(&self.signal, signal)
    }

    pub(crate) fn park(&self) -> bool {
        self.signal.park()
    }

    pub(crate) fn finish(self, surface: &Arc<wgpu::Surface<'static>>) -> Result<UiOutput, String> {
        let (texture, waiting) = self
            .result
            .try_recv()
            .map_err(|_| "drawable acquisition failed")?;
        if !Arc::ptr_eq(&self.source, surface) {
            return Err("surface changed during drawable acquisition".into());
        }
        let (native, regular) = match texture {
            UiTexture::Metal(frame) => (frame.map(Acquired::take), None),
            UiTexture::Surface(frame) => (None, Some(frame)),
        };
        Ok(UiOutput {
            native,
            regular,
            waiting,
            elapsed: self.since.elapsed(),
        })
    }
}

pub(crate) struct UiOutput {
    pub native: Option<Frame>,
    pub regular: Option<wgpu::CurrentSurfaceTexture>,
    pub waiting: u64,
    pub elapsed: std::time::Duration,
}

pub(crate) struct Pending {
    signal: Arc<DrawableSignal>,
    source: std::sync::Arc<wgpu::Surface<'static>>,
    result: std::sync::mpsc::Receiver<Option<Acquired>>,
}

impl Pending {
    pub(crate) fn enabled(automatic: bool) -> bool {
        static ENABLED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
        ENABLED
            .get_or_init(|| std::env::var_os("XRACK_METAL_PREFETCH").map(|v| v == "1"))
            .unwrap_or(automatic)
    }

    pub(crate) fn start(
        surface: &std::sync::Arc<wgpu::Surface<'static>>,
        device: &wgpu::Device,
        gpu_probe: bool,
        events: super::WindowEvents,
        gate: &super::game_pacing::Gate,
    ) -> Option<Self> {
        // Isolate blocking layer waits from application Tokio tasks. There
        // is at most one acquisition per actively redrawing game window.
        let runtime = acquisition_pool()?;
        let source = surface.clone();
        let device = device.clone();
        let (tx, result) = std::sync::mpsc::sync_channel(1);
        let signal = Arc::new(DrawableSignal::default());
        let notify = Notify(signal.clone(), events);
        if !gate.when_available(move || {
            runtime.spawn_blocking(move || {
                let _notify = notify;
                let frame = objc2::rc::autoreleasepool(|_| acquire(&source, &device, gpu_probe));
                let _ = tx.send(frame.map(Acquired));
            });
        }) {
            return None;
        }
        Some(Self {
            signal,
            source: surface.clone(),
            result,
        })
    }

    pub(crate) fn matches(&self, signal: &Arc<DrawableSignal>) -> bool {
        Arc::ptr_eq(&self.signal, signal)
    }
    pub(crate) fn park(&self) -> bool {
        self.signal.park()
    }

    pub(crate) fn finish(self, surface: &std::sync::Arc<wgpu::Surface<'static>>) -> Option<Frame> {
        debug_assert_eq!(self.signal.0.load(Ordering::Acquire), DrawableSignal::DONE);
        let result = self.result.try_recv().ok()??;
        std::sync::Arc::ptr_eq(surface, &self.source).then_some(result.0)
    }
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
    let acquiring = Instant::now();
    let drawable: Option<Retained<AnyObject>> = unsafe { msg_send![&**layer, nextDrawable] };
    let acquire_us = acquiring.elapsed().as_micros() as u64;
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

fn profile_presentation(anchor: u64, now: f64, presented: f64) -> Option<u64> {
    let delta = (presented - now) * 1_000_000.0;
    (delta.is_finite() && delta >= 0.).then(|| anchor.saturating_add(delta.round() as u64))
}

#[test]
fn display_and_submission_share_the_profile_origin() {
    assert_eq!(
        profile_presentation(1200, 435204., 435204.0166667),
        Some(17867)
    );
    assert_eq!(profile_presentation(1200, 435204., 435203.99), None);
    assert_eq!(profile_presentation(1200, 435204., f64::NAN), None);
}

impl Frame {
    pub(crate) fn encode_present(
        &self,
        device: &wgpu::Device,
        (feedback, cadence): (Option<PresentationFeedback>, PresentationCadenceFeedback),
        timeline: Option<(
            PresentedFrameTiming,
            Option<crate::frame_profiler::Presented>,
        )>,
        input: Option<Instant>,
        timer: Option<TimerStamp>,
        pending: Option<(super::game_pacing::Ticket, super::WindowEvents, u16)>,
    ) -> Result<[Option<wgpu::CommandBuffer>; 2], String> {
        // Sample both clocks together on the thread encoding this frame. The callback
        // contains only Send data and never accesses live UI state.
        let now = unsafe { CACurrentMediaTime() };
        let timeline = timeline.map(|(capture, stream)| {
            let anchor = capture.time_at(Instant::now());
            (capture, anchor, stream)
        });
        let profile_anchor = timeline.as_ref().map(|(_, anchor, _)| *anchor);
        let input = input.map(|input| now - input.elapsed().as_secs_f64());
        let timer =
            timer.map(|stamp| (stamp.sequence, now - stamp.started.elapsed().as_secs_f64()));
        let extent = [self.texture.width(), self.texture.height()];
        let gpu_frame = gpu_probe(&self.texture, self.gpu_probe);
        if let Some(frame) = gpu_frame {
            let elapsed = self.acquire_us;
            eprintln!("xrack_metal event=acquire frame={frame} elapsed_us={elapsed}");
        }
        let pacing = pending
            .as_ref()
            .and_then(|(ticket, _, _)| ticket.presentation())
            .map(|sample| (sample, Instant::now()));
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
                if let Some((sample, submitted)) = &pacing
                    && (0.0..=1.0).contains(&(presented - now))
                {
                    sample.record(
                        *submitted,
                        *submitted + std::time::Duration::from_secs_f64(presented - now),
                    );
                }
                cadence.record(host_micros);
                if let Some((capture, anchor, stream)) = &timeline
                    && let Some(at) = profile_presentation(*anchor, now, presented)
                {
                    // Both CSV streams use the profiler epoch. Cadence and
                    // native input above use the absolute Metal clock.
                    if let Some(stream) = stream {
                        stream.record(at);
                    }
                    capture.record(at);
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
                        let _: () = msg_send![buffer, presentDrawable: &*self.drawable, afterMinimumDuration: interval];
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
            // Map the GPU completion marker to the profile clock without
            // treating the end of queue submission as the start of GPU work.
            if let Some(anchor) = profile_anchor {
                let media = (now * 1_000_000.0) as u64;
                eprintln!(
                    "xrack_metal event=submit frame={frame} time_us={host} media_us={media} profile_us={anchor}"
                );
            } else {
                eprintln!("xrack_metal event=submit frame={frame} time_us={host}");
            }
        }
        Ok([marker, Some(encoder.finish())])
    }
}

#[cfg(test)]
#[test]
fn drawable_completion_wakes_once_only_after_parking() {
    let ready = DrawableSignal::default();
    assert!(!ready.complete());
    assert!(!ready.park());
    let late = DrawableSignal::default();
    assert!(late.park());
    assert!(late.park());
    assert!(late.complete());
    assert!(!late.complete());
    assert!(!late.park());
    for _ in 0..32 {
        let race = DrawableSignal::default();
        std::thread::scope(|s| {
            let work = s.spawn(|| race.complete());
            let parked = race.park();
            assert_eq!(parked, work.join().unwrap());
            assert!(!race.park());
        });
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
