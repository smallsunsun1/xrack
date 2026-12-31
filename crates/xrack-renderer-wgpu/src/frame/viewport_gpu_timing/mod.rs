//! Commands and GPU timestamps attributed to their recording viewport.
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ops::Range,
    rc::Rc,
    sync::{Arc, Mutex, mpsc},
};

use xrack_runtime::{ViewportGpuFrame, ViewportGpuPass, ViewportGpuStats, ViewportPassKind};

use super::viewport_commands::{PassCommands, ViewportCommands};

use crate::scene3d::RenderSampleTarget;

pub(crate) mod deferred;
pub(crate) mod profile;
mod queries;
pub(crate) use queries::QueryPages;

mod capture;
pub use capture::GpuPassCapture;
use capture::Request;
const UI: usize = usize::MAX;

#[derive(Default)]
pub(crate) struct ViewportGpuTimer {
    effect_timing: bool,
    trace: Option<FrameTrace>,
    lod: SceneBudgetTiming,
    resolve_after_ui: bool,
    frame_feedback: Option<u64>,
    capture: Option<Request>,
    feedback: Option<Feedback>,
    slots: [Option<Slot>; 3],
    recording: Option<Recording>,
    frame: Option<u64>,
    epoch: u64,
}

// Only accept measurements recorded since the current controller was enabled.
// Never publish an older readback after a newer slot has completed.
#[derive(Default)]
struct SceneBudgetTiming {
    since: Option<u64>,
    latest: Option<(u64, u64)>,
}

impl SceneBudgetTiming {
    fn observe(&mut self, frame: u64, span: Option<u64>) {
        if let Some(ns) = span.filter(|&ns| ns > 0)
            && self.since.is_some_and(|first| frame >= first)
            && self.latest.is_none_or(|(last, _)| frame > last)
        {
            self.latest = Some((frame, ns));
        }
    }
}

impl crate::Renderer {
    /// Request scene timestamps without enabling draw-command inspection.
    #[doc(hidden)]
    pub fn set_lod_timing_enabled(&mut self, enabled: bool) {
        let lod = &mut self.viewport_gpu_timing.lod;
        if enabled != lod.since.is_some() {
            lod.since = enabled.then(|| self.scene3d.viewport_collector.frame().saturating_add(1));
            lod.latest = None;
        }
    }

    /// Newest complete scene interval. UI passes are excluded.
    #[doc(hidden)]
    pub fn lod_gpu_span(&self) -> Option<(u64, u64)> {
        let current = self.scene3d.viewport_collector.frame();
        self.viewport_gpu_timing
            .lod
            .latest
            .filter(|(frame, _)| current.saturating_sub(*frame) <= 8)
    }
}

#[test]
fn lod_timing_rejects_stale_empty_and_out_of_order_results() {
    let mut t = SceneBudgetTiming::default();
    t.observe(1, Some(123));
    t.since = Some(5);
    t.observe(4, Some(100));
    t.observe(5, None);
    t.observe(6, Some(0));
    assert_eq!(t.latest, None);
    t.observe(8, Some(101));
    t.observe(7, Some(103));
    assert_eq!(t.latest, Some((8, 101)));
}

/// Independent of command inspection, so profiling can observe bundle hits.
struct FrameTrace {
    serial: u64,
    start: web_time::Instant,
    scene_us: u128,
}

struct Feedback {
    tx: mpsc::SyncSender<Option<u64>>,
    single_view: bool,
    include_ui: bool,
}
/// Span of actual viewport work. Raster and compute can overlap, and the
/// last recorded pass need not be the last one to retire.
fn gpu_span(bytes: &[u8], period: f32) -> Option<u64> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(16) || !period.is_finite() || period <= 0. {
        return None;
    }
    let mut first = u64::MAX;
    let mut last = 0;
    for pair in bytes.as_chunks::<16>().0 {
        let start = u64::from_ne_bytes(pair[..8].try_into().ok()?);
        let end = u64::from_ne_bytes(pair[8..].try_into().ok()?);
        if start == 0 || end < start {
            return None;
        }
        first = first.min(start);
        last = last.max(end);
    }
    let duration = ((last - first) as f64 * f64::from(period)).round() as u64;
    (1..=1_000_000_000).contains(&duration).then_some(duration)
}
#[cfg(test)]
#[test]
fn frame_span_handles_overlap_and_bad_samples() {
    let ticks = |values: &[u64]| {
        values
            .iter()
            .flat_map(|x| x.to_ne_bytes())
            .collect::<Vec<_>>()
    };
    assert_eq!(gpu_span(&ticks(&[10, 80, 20, 50]), 2.), Some(140));
    assert_eq!(gpu_span(&ticks(&[10, 20, 40, 60]), 1.), Some(50));
    assert_eq!(gpu_span(&ticks(&[40, 30]), 1.), None);
    assert_eq!(gpu_span(&ticks(&[10, 20, 0, 80]), 1.), None);
    assert_eq!(gpu_span(&ticks(&[10, 20, 30]), 1.), None);
}
struct Slot {
    labels: Arc<Mutex<Labels>>,
    pending: Option<Pending>,
}

struct Recording {
    slot: usize,
    frame: u64,
    passes: Rc<RefCell<Passes>>,
}

struct Pending {
    frame_feedback: Option<u64>,
    capture: Option<Request>,
    feedback: Option<Feedback>,
    private: bool,
    frame: u64,
    epoch: u64,
    passes: Passes,
    ready: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

// The UI recording worker shares labels and the timestamp pool, never
// viewport objects or UI state. Seal at resolve to exclude late markers.
struct Labels {
    entries: Vec<(usize, String)>,
    truncated: bool,
    sealed: bool,
    device: wgpu::Device,
    queries: QueryPages,
}
impl Labels {
    fn reserve(&mut self, view: usize, label: &str) -> Option<(wgpu::QuerySet, u32)> {
        if self.sealed || self.truncated {
            return None;
        }
        let Some(pair) = self.queries.reserve(&self.device, self.entries.len()) else {
            self.truncated = true;
            return None;
        };
        self.entries.push((view, label.to_owned()));
        Some(pair)
    }
}

pub(crate) struct Resolve {
    labels: Arc<Mutex<Labels>>,
    complete: mpsc::SyncSender<Result<(), wgpu::BufferAsyncError>>,
}
impl Resolve {
    pub(crate) fn encode(self, device: &wgpu::Device, encoder: &mut Option<wgpu::CommandEncoder>) {
        let mut labels = self.labels.lock().unwrap_or_else(|p| p.into_inner());
        labels.sealed = true;
        let count = labels.entries.len();
        if count == 0 {
            return;
        }
        let encoder = encoder.get_or_insert_with(|| {
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("XRack frame timestamp readback"),
            })
        });
        let bytes = labels.queries.resolve(encoder, count);
        let complete = self.complete;
        encoder.map_buffer_on_submit(
            &labels.queries.read,
            wgpu::MapMode::Read,
            0..bytes,
            move |result| {
                let _ = complete.send(result);
            },
        );
    }
}

struct Passes {
    effect_frame: Option<profile::FrameWatch>,
    inspected: bool,
    labels: Arc<Mutex<Labels>>,
    spans: Vec<profile::Span>,
    viewports: Vec<Viewport>,
    entries: Vec<(usize, String)>,
    truncated: bool,
}

struct Viewport {
    resolution: Option<mpsc::SyncSender<(u64, u64, usize)>>,
    path: Vec<usize>,
    id: Option<String>,
    samples: Vec<RenderSampleTarget>,
}

// Attach to the actual timing scope. Identical viewport IDs in repeated rows
// and captures must not share a controller or a delayed readback.
pub(crate) fn track_resolution(tx: mpsc::SyncSender<(u64, u64, usize)>) {
    ACTIVE.with(|active| {
        if let Some(timing) = active.borrow().as_ref().and_then(|a| a.timing.as_ref()) {
            timing.passes.borrow_mut().viewports[timing.view].resolution = Some(tx);
        }
    });
}

fn resolution_spans(
    views: &[Viewport],
    entries: &[(usize, String)],
    bytes: &[u8],
    period: f32,
    frame: u64,
) {
    if entries.len() * 16 != bytes.len() {
        return;
    }
    let count = views.iter().filter(|v| v.resolution.is_some()).count();
    if count == 0 {
        return;
    }
    // Preserve the full frame (including UI) for a single view. With multiple
    // views exclude shared UI and measure each span without summing overlaps.
    if let [only] = views {
        if let (Some(tx), Some(ns)) = (&only.resolution, gpu_span(bytes, period)) {
            let _ = tx.try_send((frame, ns, 1));
        }
        return;
    }
    let mut spans = vec![(u64::MAX, 0u64, true); views.len()];
    for ((index, _), pair) in entries.iter().zip(bytes.as_chunks::<16>().0) {
        if *index == UI {
            continue;
        }
        let Some(span) = spans.get_mut(*index) else {
            return;
        };
        let [a, b] = pair.as_chunks::<8>().0 else {
            return;
        };
        let start = u64::from_ne_bytes(*a);
        let end = u64::from_ne_bytes(*b);
        span.0 = span.0.min(start);
        span.1 = span.1.max(end);
        span.2 &= start != 0 && end >= start;
    }
    for (view, (first, last, valid)) in views.iter().zip(spans) {
        if let Some(tx) = &view.resolution
            && valid
            && last > first
            && period.is_finite()
            && period > 0.
        {
            let ns = ((last - first) as f64 * f64::from(period)).round() as u64;
            if (1..=1_000_000_000).contains(&ns) {
                let _ = tx.try_send((frame, ns, count));
            }
        }
    }
}

#[test]
fn render_feature_resolution_feedback_is_scoped() {
    let (a, rx) = mpsc::sync_channel(2);
    let (b, ry) = mpsc::sync_channel(2);
    let view = |tx| Viewport {
        resolution: Some(tx),
        path: vec![],
        id: None,
        samples: vec![],
    };
    let views = [view(a), view(b)];
    let entries = [0, 1, 0, UI].map(|i| (i, String::new()));
    let bytes: Vec<_> = [100u64, 160, 120, 130, 140, 180, 200, 500]
        .into_iter()
        .flat_map(u64::to_ne_bytes)
        .collect();
    resolution_spans(&views, &entries, &bytes, 2., 7);
    assert_eq!(rx.try_recv().unwrap(), (7, 160, 2));
    assert_eq!(ry.try_recv().unwrap(), (7, 20, 2));
    resolution_spans(&views, &entries, &bytes[..32], 2., 8);
    assert!(rx.try_recv().is_err() && ry.try_recv().is_err());
}

struct ActiveViewport {
    commands: Option<ViewportCommands>,
    timing: Option<ActiveTiming>,
}

struct ActiveTiming {
    passes: Rc<RefCell<Passes>>,
    view: usize,
}

thread_local! {
    static ACTIVE: RefCell<Option<ActiveViewport>> = const { RefCell::new(None) };
}

pub(crate) struct ViewportScope(Option<ActiveViewport>);

impl Drop for ViewportScope {
    fn drop(&mut self) {
        ACTIVE.with(|active| active.replace(self.0.take()));
    }
}

impl Slot {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            labels: Arc::new(Mutex::new(Labels {
                entries: Vec::new(),
                truncated: false,
                sealed: false,
                device: device.clone(),
                queries: QueryPages::frame(device),
            })),
            pending: None,
        }
    }

    fn start(&mut self, device: &wgpu::Device) -> Arc<Mutex<Labels>> {
        if let Some(lock) = Arc::get_mut(&mut self.labels) {
            let labels = lock.get_mut().unwrap_or_else(|p| p.into_inner());
            labels.entries.clear();
            labels.truncated = false;
            labels.sealed = false;
        } else {
            // A UI scope still owns the old provider. Its timestamps must
            // never be inserted in a new frame using the same ring slot.
            *self = Self::new(device);
        }
        self.labels.clone()
    }
}

impl ViewportGpuTimer {
    pub(crate) fn start_render(&mut self, frame: Option<u64>) {
        self.start_frame(frame);
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if let Some(serial) = frame
            && *ENABLED.get_or_init(|| std::env::var("XRACK_VIEWPORT_TRACE").as_deref() == Ok("1"))
        {
            self.trace = Some(FrameTrace {
                serial,
                start: web_time::Instant::now(),
                scene_us: 0,
            });
        }
    }

    pub(crate) fn submitted_scene(&mut self) {
        if let Some(t) = &mut self.trace {
            t.scene_us = t.start.elapsed().as_micros();
        }
    }

    pub(crate) fn submitted_canvas(&self, early: bool, groups: u64) {
        if let Some(t) = &self.trace {
            eprintln!(
                "viewport cpu frame={} early={} scene_us={} record_us={} atlas_groups={groups}",
                t.serial,
                u8::from(early),
                t.scene_us,
                t.start.elapsed().as_micros()
            );
        }
    }

    pub fn start_frame(&mut self, frame: Option<u64>) {
        self.effect_timing = false;
        self.trace = None;
        self.recording = None;
        self.resolve_after_ui = false;
        self.frame_feedback = None;
        self.feedback = None;
        self.frame = frame;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn measure_budget(&mut self, tx: mpsc::SyncSender<Option<u64>>) {
        self.feedback.get_or_insert(Feedback {
            include_ui: false,
            tx,
            single_view: false,
        });
    }

    /// Independent from the optional per-viewport calibration channel.
    /// Includes the painter passes without triggering command inspection.
    pub(crate) fn measure_frame(&mut self, serial: u64) {
        self.frame_feedback = Some(serial);
    }
    /// Let a new raster size settle before changing the second quality knob.
    pub(crate) fn resolution_changed(&mut self) {
        if let (Some(frame), Some(first)) = (self.frame, self.lod.since.as_mut()) {
            *first = frame.saturating_add(8);
            self.lod.latest = None;
        }
    }

    pub(crate) fn measure_effects(&mut self) {
        self.effect_timing = true;
    }
    fn include_ui(&self) -> bool {
        self.capture.is_some()
            || self.effect_timing
            || self.frame_feedback.is_some()
            || self.feedback.as_ref().is_some_and(|f| f.include_ui)
    }
    pub(crate) fn measure_geometry(&mut self, tx: mpsc::SyncSender<Option<u64>>) {
        if self.feedback.is_none() {
            self.feedback = Some(Feedback {
                tx,
                single_view: true,
                include_ui: false,
            });
        }
    }
    #[cfg(xrg_live)]
    pub(crate) fn measure(&mut self, tx: mpsc::SyncSender<Option<u64>>) {
        self.feedback = Some(Feedback {
            tx,
            include_ui: true,
            single_view: false,
        });
    }
    pub fn invalidate(&mut self) {
        self.capture = None;
        self.start_frame(None);
        self.epoch = self.epoch.wrapping_add(1);
        self.lod.latest = None;
    }

    pub fn enter(
        &mut self,
        device: &wgpu::Device,
        path: &[usize],
        id: Option<&str>,
        samples: &[RenderSampleTarget],
        commands: &ViewportCommands,
    ) -> ViewportScope {
        let timing = self.timed_view(device, path, id, samples);
        if let Some(timing) = &timing {
            timing.passes.borrow_mut().inspected = true;
        }
        ViewportScope(ACTIVE.with(|active| {
            active.replace(Some(ActiveViewport {
                commands: Some(commands.clone()),
                timing,
            }))
        }))
    }

    // A tuner may need timestamps when no user-facing inspector is open.
    // Do not start command tracking or suppress the render-bundle fast path.
    pub(crate) fn tune_view(
        &mut self,
        d: &wgpu::Device,
        path: &[usize],
        id: Option<&str>,
    ) -> Option<ViewportScope> {
        if !crate::feature_profile::active()
            && self.trace.is_none()
            && !self.include_ui()
            && (self.lod.since.is_none() || self.frame.is_none())
        {
            self.feedback.as_ref()?;
        }
        let timing = self.timed_view(d, path, id, &[])?;
        Some(ViewportScope(ACTIVE.with(|active| {
            active.replace(Some(ActiveViewport {
                commands: None,
                timing: Some(timing),
            }))
        })))
    }

    fn timed_view(
        &mut self,
        device: &wgpu::Device,
        path: &[usize],
        id: Option<&str>,
        samples: &[RenderSampleTarget],
    ) -> Option<ActiveTiming> {
        let passes = self.allocate(device)?;
        let mut collection = passes.borrow_mut();
        let view = collection.viewports.len();
        collection.viewports.push(Viewport {
            resolution: None,
            path: path.to_vec(),
            id: id.map(str::to_owned),
            samples: samples.to_vec(),
        });
        drop(collection);
        Some(ActiveTiming { view, passes })
    }

    fn allocate(&mut self, device: &wgpu::Device) -> Option<Rc<RefCell<Passes>>> {
        let frame = self.frame.or_else(|| {
            (self.feedback.is_some()
                || self.include_ui()
                || crate::feature_profile::active()
                    && device.features().contains(wgpu::Features::TIMESTAMP_QUERY))
            .then_some(0)
        })?;
        if self.recording.is_none() {
            let index = self
                .slots
                .iter()
                .position(|slot| slot.as_ref().is_none_or(|slot| slot.pending.is_none()))?;
            let slot = self.slots[index].get_or_insert_with(|| Slot::new(device));
            self.recording = Some(Recording {
                slot: index,
                frame,
                passes: Rc::new(RefCell::new(Passes {
                    effect_frame: None,
                    inspected: false,
                    labels: slot.start(device),
                    spans: Vec::new(),
                    viewports: Vec::new(),
                    entries: Vec::new(),
                    truncated: false,
                })),
            });
        }
        Some(self.recording.as_ref()?.passes.clone())
    }
    pub(crate) fn ui_scope(
        &mut self,
        device: &wgpu::Device,
    ) -> xrack_painter::renderer::timing::Scope {
        use xrack_painter::renderer::timing;
        if !self.include_ui() {
            return timing::scope(None);
        }
        let Some(passes) = self.allocate(device) else {
            return timing::scope(None);
        };
        let passes = passes.borrow();
        let labels = passes.labels.clone();
        #[cfg(target_family = "wasm")]
        use std::rc::Rc as Provider;
        #[cfg(not(target_family = "wasm"))]
        use std::sync::Arc as Provider;
        timing::scope(Some(Provider::new(move |label| {
            labels
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .reserve(UI, label)
        })))
    }
    // Only the last canvas flush can resolve UI markers. The readback buffer
    // shares the queue submission and comes after the canvas and transfer.
    pub fn finish_scene(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut super::composition::SceneEncoder,
    ) {
        if self.include_ui() {
            self.resolve_after_ui = true;
        } else if let Some(resolve) = self.take_resolve() {
            resolve.encode(device, encoder.commands());
        }
    }
    pub(crate) fn take_ui_resolve(&mut self) -> Option<Resolve> {
        if !std::mem::take(&mut self.resolve_after_ui) {
            return None;
        }
        self.take_resolve()
    }
    #[cfg(test)]
    pub fn finish(&mut self, device: &wgpu::Device, encoder: &mut Option<wgpu::CommandEncoder>) {
        if let Some(resolve) = self.take_resolve() {
            resolve.encode(device, encoder);
        }
    }
    fn take_resolve(&mut self) -> Option<Resolve> {
        let capture = self.capture.take();
        let frame_feedback = self.frame_feedback.take();
        let feedback = self.feedback.take();
        let recording = self.recording.take()?;
        let passes = Rc::try_unwrap(recording.passes).ok()?.into_inner();
        let slot = self.slots[recording.slot].as_mut()?;
        let (complete, ready) = mpsc::sync_channel(1);
        let resolve = Resolve {
            labels: passes.labels.clone(),
            complete,
        };
        slot.pending = Some(Pending {
            frame_feedback,
            feedback,
            capture,
            private: self.frame.is_none(),
            frame: recording.frame,
            epoch: self.epoch,
            passes,
            ready,
        });
        Some(resolve)
    }

    pub fn pending(&self) -> bool {
        self.slots
            .iter()
            .flatten()
            .any(|slot| slot.pending.is_some())
    }

    pub fn sample_pending(&self) -> bool {
        self.slots
            .iter()
            .flatten()
            .filter_map(|slot| slot.pending.as_ref())
            .any(|pending| {
                pending
                    .passes
                    .viewports
                    .iter()
                    .any(|viewport| !viewport.samples.is_empty())
            })
    }

    pub fn poll(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> (Option<ViewportGpuFrame>, bool) {
        if !self.pending() {
            return (None, false);
        }
        let _ = device.poll(wgpu::PollType::Poll);
        let mut latest: Option<ViewportGpuFrame> = None;
        let mut sampled = false;
        for slot in self.slots.iter_mut().flatten() {
            let Some(readiness) = slot
                .pending
                .as_ref()
                .map(|pending| pending.ready.try_recv())
            else {
                continue;
            };
            if matches!(readiness, Err(mpsc::TryRecvError::Empty)) {
                continue;
            }
            let Some(mut pending) = slot.pending.take() else {
                continue;
            };
            if !matches!(readiness, Ok(Ok(()))) {
                continue;
            }
            let readback = {
                let mut labels = slot.labels.lock().unwrap_or_else(|p| p.into_inner());
                pending.passes.entries = std::mem::take(&mut labels.entries);
                pending.passes.truncated = labels.truncated;
                labels.queries.read.clone()
            };
            if pending.epoch == self.epoch {
                let bytes = pending.passes.entries.len() as u64 * 2 * u64::from(wgpu::QUERY_SIZE);
                if let Ok(mapped) = readback.slice(0..bytes).get_mapped_range() {
                    let period = queue.get_timestamp_period();
                    if let Some(watch) = pending.passes.effect_frame.take() {
                        let ns = if pending.passes.truncated {
                            None
                        } else {
                            gpu_span(&mapped, period)
                        };
                        watch.publish(ns, &pending.passes.entries);
                    }
                    // Scale against the elapsed span, never the sum of
                    // overlapping vertex, fragment and compute intervals.
                    if let Some(serial) = pending.frame_feedback
                        && !pending.passes.truncated
                    {
                        resolution_spans(
                            &pending.passes.viewports,
                            &pending.passes.entries,
                            &mapped,
                            period,
                            serial,
                        );
                    }
                    let timeline = (pending.capture.is_some()
                        || pending.frame_feedback.is_some()
                            && (pending.feedback.is_some()
                                || self.trace.is_some()
                                || self.lod.since.is_some()))
                    .then(|| capture::timeline(&pending.passes.entries, &mapped, period));
                    let span = if let Some(rows) = &timeline {
                        capture::scene_span(rows)
                    } else {
                        gpu_span(&mapped, period)
                    };
                    if !pending.passes.truncated && !pending.private {
                        self.lod.observe(pending.frame, span);
                    }
                    if let Some(Feedback {
                        tx,
                        single_view,
                        include_ui,
                    }) = pending.feedback
                    {
                        let ns = if pending.passes.truncated
                            || single_view && pending.passes.viewports.len() != 1
                        {
                            None
                        } else if include_ui {
                            gpu_span(&mapped, period)
                        } else {
                            span
                        };
                        let _ = tx.try_send(ns);
                    }
                    if self.trace.is_some()
                        && !pending.passes.truncated
                        && let Some(ns) = span
                    {
                        eprintln!(
                            "viewport gpu frame={} span_ns={} passes={}",
                            pending.frame,
                            ns,
                            pending.passes.entries.len()
                        );
                    }
                    if !pending.passes.inspected
                        && pending.capture.is_none()
                        && pending.passes.spans.is_empty()
                    {
                        // Timing-only consumers need no command report or per-pass maps.
                        drop(mapped);
                        readback.unmap();
                        continue;
                    }
                    let (frame, published) = sum_passes(
                        pending.frame,
                        pending.passes,
                        &mapped,
                        queue.get_timestamp_period(),
                    );
                    if let Some(capture) = pending.capture {
                        capture.publish(&frame, span, timeline.unwrap_or_default());
                    }
                    sampled |= published;
                    if !pending.private
                        && latest
                            .as_ref()
                            .is_none_or(|latest| latest.frame < frame.frame)
                    {
                        latest = Some(frame);
                    }
                }
            }
            readback.unmap();
        }
        (latest, sampled)
    }
}

fn sum_passes(frame: u64, passes: Passes, bytes: &[u8], period: f32) -> (ViewportGpuFrame, bool) {
    for span in passes.spans {
        span.resolve(bytes, period);
    }
    let mut totals: Vec<BTreeMap<String, (u32, u64)>> = (0..passes.viewports.len())
        .map(|_| BTreeMap::new())
        .collect();
    let mut truncated = passes.truncated;
    for ((index, label), pair) in passes.entries.into_iter().zip(bytes.as_chunks::<16>().0) {
        if index == UI {
            continue;
        }
        let [begin, end] = pair.as_chunks::<8>().0 else {
            continue;
        };
        let begin = u64::from_ne_bytes(*begin);
        let end = u64::from_ne_bytes(*end);
        if begin == 0 || end < begin {
            truncated = true;
            continue;
        }
        let nanos = ((end - begin) as f64 * f64::from(period)).round() as u64;
        let result = totals[index].entry(label).or_default();
        result.0 += 1;
        result.1 = result.1.saturating_add(nanos);
    }
    let mut sampled = false;
    let views = passes
        .viewports
        .into_iter()
        .zip(totals)
        .filter(|(_, totals)| !totals.is_empty())
        .map(|(viewport, totals)| {
            let gpu_nanos = totals
                .values()
                .map(|&(_, nanos)| nanos)
                .fold(0u64, u64::saturating_add);
            let passes = totals
                .into_iter()
                .map(|(name, (count, gpu_nanos))| ViewportGpuPass {
                    name,
                    count,
                    gpu_nanos,
                })
                .collect();
            let stats = ViewportGpuStats {
                path: viewport.path,
                id: viewport.id,
                gpu_nanos,
                passes,
            };
            for sample in viewport.samples {
                if let Some(handle) = sample.target.resolve() {
                    sampled |=
                        handle.publish_render_stats_gpu(sample.revision, frame, &stats, truncated);
                }
            }
            stats
        })
        .collect();
    (
        ViewportGpuFrame {
            frame,
            truncated,
            views,
        },
        sampled,
    )
}

pub(crate) fn mark_untracked_commands() {
    ACTIVE.with(|active| {
        if let Some(commands) = active.borrow().as_ref().and_then(|a| a.commands.as_ref()) {
            commands.mark_incomplete();
        }
    });
}

fn observe_pass(
    kind: ViewportPassKind,
    label: Option<&str>,
    timestamp: bool,
) -> (Option<PassCommands>, Option<(wgpu::QuerySet, u32)>) {
    ACTIVE.with(|active| {
        let active = active.borrow();
        let Some(active) = active.as_ref() else {
            return (None, None);
        };
        let counts = active
            .commands
            .as_ref()
            .map(|commands| commands.begin_pass(kind, label));
        let query = active
            .timing
            .as_ref()
            .filter(|_| timestamp)
            .and_then(|timing| {
                let passes = timing.passes.borrow();
                passes
                    .labels
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .reserve(timing.view, label.unwrap_or("3D pass"))
            });
        (counts, query)
    })
}

/// A bundle is speculative. A window never waits for compilation to render
/// a frame. Only immutable device handles cross the worker boundary.
pub(crate) enum BundleHandle {
    Ready(wgpu::RenderBundle),
    #[cfg(not(target_family = "wasm"))]
    Pending(Arc<std::sync::OnceLock<wgpu::RenderBundle>>),
}
impl BundleHandle {
    pub(crate) fn get(&self) -> Option<&wgpu::RenderBundle> {
        match self {
            Self::Ready(bundle) => Some(bundle),
            #[cfg(not(target_family = "wasm"))]
            Self::Pending(slot) => slot.get(),
        }
    }
}

pub(crate) type BundleBuilds = RefCell<Vec<BundleBuild>>;
pub(crate) struct BundleBuild {
    #[cfg(not(target_family = "wasm"))]
    recording: BundleRecording,
    #[cfg(not(target_family = "wasm"))]
    slot: Arc<std::sync::OnceLock<wgpu::RenderBundle>>,
}
#[cfg(not(target_family = "wasm"))]
impl BundleBuild {
    pub(crate) fn run(self, device: &wgpu::Device) {
        if Arc::strong_count(&self.slot) > 1 {
            let _ = self.slot.set(self.recording.encode(device));
        }
    }
}

struct BundleRecording {
    commands: Vec<BundleCommand>,
    color: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    samples: u32,
}
impl BundleRecording {
    fn encode(&self, device: &wgpu::Device) -> wgpu::RenderBundle {
        let (color, depth, samples) = (self.color, self.depth, self.samples);
        let mut encoder =
            device.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                label: Some("XRack opaque geometry commands"),
                color_formats: &[Some(color)],
                depth_stencil: Some(wgpu::RenderBundleDepthStencil {
                    format: depth,
                    depth_read_only: false,
                    stencil_read_only: true,
                }),
                sample_count: samples,
                multiview: None,
            });
        for command in &self.commands {
            command.encode(&mut encoder);
        }
        encoder.finish(&wgpu::RenderBundleDescriptor::default())
    }
}

enum BundleCommand {
    Bind(u32, wgpu::BindGroup, Vec<u32>),
    Pipeline(wgpu::RenderPipeline),
    Vertex(u32, wgpu::Buffer, Range<u64>),
    Index(wgpu::Buffer, Range<u64>, wgpu::IndexFormat),
    Draw(Range<u32>, Range<u32>),
    Indexed(Range<u32>, i32, Range<u32>),
    Indirect(wgpu::Buffer, u64, bool),
}

impl BundleCommand {
    fn encode<'a>(&'a self, encoder: &mut wgpu::RenderBundleEncoder<'a>) {
        match self {
            Self::Bind(index, group, offsets) => encoder.set_bind_group(*index, group, offsets),
            Self::Pipeline(pipeline) => encoder.set_pipeline(pipeline),
            Self::Vertex(slot, buffer, range) => {
                encoder.set_vertex_buffer(*slot, buffer.slice(range.clone()))
            }
            Self::Index(buffer, range, format) => {
                encoder.set_index_buffer(buffer.slice(range.clone()), *format)
            }
            Self::Indirect(args, offset, false) => encoder.draw_indirect(args, *offset),
            Self::Indirect(args, offset, true) => encoder.draw_indexed_indirect(args, *offset),
            Self::Draw(vertices, instances) => encoder.draw(vertices.clone(), instances.clone()),
            Self::Indexed(indices, base, instances) => {
                encoder.draw_indexed(indices.clone(), *base, instances.clone())
            }
        }
    }
}

pub(crate) struct RecordedRenderPass<'a> {
    trace: Option<crate::rdg::Recorded>,
    pass: deferred::Render<'a>,
    counts: Option<PassCommands>,
    bundle_commands: Option<Vec<BundleCommand>>,
}

impl<'a> RecordedRenderPass<'a> {
    pub fn records_commands(&self) -> bool {
        self.counts.is_some()
    }

    pub fn begin_bundle(&mut self, globals: &wgpu::BindGroup, environment: &wgpu::BindGroup) {
        self.bundle_commands = Some(vec![
            BundleCommand::Bind(0, globals.clone(), Vec::new()),
            BundleCommand::Bind(2, environment.clone(), Vec::new()),
        ]);
    }

    pub fn finish_bundle(
        &mut self,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        samples: u32,
        deferred: Option<&BundleBuilds>,
    ) -> Option<BundleHandle> {
        let commands = self.bundle_commands.take()?;
        let recording = BundleRecording {
            commands,
            color,
            depth,
            samples,
        };
        #[cfg(not(target_family = "wasm"))]
        if let Some(queue) = deferred
            && queue.borrow().len() < 32
        {
            let slot = Arc::new(std::sync::OnceLock::new());
            queue.borrow_mut().push(BundleBuild {
                recording,
                slot: slot.clone(),
            });
            return Some(BundleHandle::Pending(slot));
        }
        #[cfg(target_family = "wasm")]
        let _ = deferred;
        Some(BundleHandle::Ready(recording.encode(device)))
    }

    pub fn execute_bundle(&mut self, bundle: &wgpu::RenderBundle) {
        self.pass.execute(bundle);
    }

    pub fn untracked(mut self) -> wgpu::RenderPass<'a> {
        self.mark_incomplete();
        self.pass.raw()
    }

    pub fn untracked_mut(&mut self) -> &mut wgpu::RenderPass<'a> {
        self.mark_incomplete();
        self.pass.raw_mut()
    }

    fn mark_incomplete(&mut self) {
        self.bundle_commands = None;
        if let Some(counts) = &mut self.counts {
            counts.mark_incomplete();
        }
    }

    pub fn set_bind_group<'b, BG>(&mut self, index: u32, group: BG, offsets: &[u32])
    where
        Option<&'b wgpu::BindGroup>: From<BG>,
    {
        let group = Option::<&wgpu::BindGroup>::from(group);
        if let (Some(trace), Some(binding)) = (self.trace, group) {
            trace.bind(binding);
        }
        if let Some(commands) = &mut self.bundle_commands {
            if let Some(group) = group {
                commands.push(BundleCommand::Bind(index, group.clone(), offsets.to_vec()));
            } else {
                self.bundle_commands = None;
            }
        }
        self.pass.set_bind_group(index, group, offsets);
    }

    pub fn observe_mesh(
        &self,
        label: &'static str,
        vertices: &wgpu::Buffer,
        indices: Option<&wgpu::Buffer>,
    ) {
        if let Some(counts) = &self.counts {
            counts.mesh(label, vertices, indices);
        }
    }

    pub fn observe_material_textures(&self, textures: &[wgpu::Texture]) {
        if let Some(counts) = &self.counts {
            counts.textures(textures);
        }
    }

    pub fn set_pipeline(&mut self, pipeline: &wgpu::RenderPipeline) {
        if let Some(commands) = &mut self.bundle_commands {
            commands.push(BundleCommand::Pipeline(pipeline.clone()));
        }
        self.pass.set_pipeline(pipeline);
    }

    pub fn set_blend_constant(&mut self, color: wgpu::Color) {
        self.bundle_commands = None;
        self.pass.set_blend_constant(color);
    }

    pub fn set_index_buffer(&mut self, buffer: wgpu::BufferSlice<'_>, format: wgpu::IndexFormat) {
        if let Some(trace) = self.trace {
            trace.buffer(
                buffer.buffer(),
                buffer.offset(),
                buffer.size(),
                crate::rdg::Access::Index,
            );
        }
        if let Some(commands) = &mut self.bundle_commands {
            commands.push(BundleCommand::Index(
                buffer.buffer().clone(),
                buffer.offset()..buffer.offset() + buffer.size(),
                format,
            ));
        }
        self.pass.set_index_buffer(buffer, format);
    }

    pub fn set_vertex_buffer<'b, B>(&mut self, slot: u32, buffer: B)
    where
        Option<wgpu::BufferSlice<'b>>: From<B>,
    {
        let buffer = Option::<wgpu::BufferSlice<'b>>::from(buffer);
        if let (Some(trace), Some(slice)) = (self.trace, buffer) {
            trace.buffer(
                slice.buffer(),
                slice.offset(),
                slice.size(),
                crate::rdg::Access::Vertex,
            );
        }
        if let Some(commands) = &mut self.bundle_commands {
            if let Some(slice) = buffer {
                commands.push(BundleCommand::Vertex(
                    slot,
                    slice.buffer().clone(),
                    slice.offset()..slice.offset() + slice.size(),
                ));
            } else {
                self.bundle_commands = None;
            }
        }
        self.pass.set_vertex_buffer(slot, buffer);
    }

    pub fn set_scissor_rect(&mut self, x: u32, y: u32, width: u32, height: u32) {
        self.bundle_commands = None;
        self.pass.set_scissor_rect(x, y, width, height);
    }

    pub fn set_viewport(&mut self, x: f32, y: f32, width: f32, height: f32, near: f32, far: f32) {
        self.bundle_commands = None;
        self.pass.set_viewport(x, y, width, height, near, far);
    }

    pub fn set_stencil_reference(&mut self, reference: u32) {
        self.bundle_commands = None;
        self.pass.set_stencil_reference(reference);
    }

    pub fn draw(&mut self, vertices: Range<u32>, instances: Range<u32>) {
        self.record_draw(&vertices, &instances);
        if let Some(commands) = &mut self.bundle_commands {
            commands.push(BundleCommand::Draw(vertices.clone(), instances.clone()));
        }
        self.pass.draw(vertices, instances);
    }

    pub fn draw_indexed(&mut self, indices: Range<u32>, base_vertex: i32, instances: Range<u32>) {
        self.record_draw(&indices, &instances);
        if let Some(commands) = &mut self.bundle_commands {
            commands.push(BundleCommand::Indexed(
                indices.clone(),
                base_vertex,
                instances.clone(),
            ));
        }
        self.pass.draw_indexed(indices, base_vertex, instances);
    }

    /// The bundle recorder only represents individual draws. Decline
    /// before changing state when the caller must record a bundle.
    pub(crate) fn allows_multi_draw(&self) -> bool {
        self.bundle_commands.is_none()
    }

    pub(crate) fn indirect_group(
        &mut self,
        args: &wgpu::Buffer,
        offset: u64,
        count: u32,
        indexed: bool,
    ) {
        debug_assert!(self.allows_multi_draw());
        if let Some(trace) = self.trace {
            let stride = if indexed { 20 } else { 16 };
            trace.buffer(
                args,
                offset,
                u64::from(count) * stride,
                crate::rdg::Access::Indirect,
            );
        }
        if let Some(counts) = &mut self.counts {
            counts.mark_incomplete();
        }
        self.pass.indirect_group(args, offset, count, indexed);
    }

    pub(crate) fn indirect(&mut self, args: &wgpu::Buffer, offset: u64, indexed: bool) {
        if let Some(trace) = self.trace {
            trace.buffer(
                args,
                offset,
                if indexed { 20 } else { 16 },
                crate::rdg::Access::Indirect,
            );
        }
        // Querying actual GPU instance counts here would serialize the frame.
        if let Some(counts) = &mut self.counts {
            counts.mark_incomplete();
        }
        if let Some(commands) = &mut self.bundle_commands {
            commands.push(BundleCommand::Indirect(args.clone(), offset, indexed));
        }
        self.pass.indirect(args, offset, indexed);
    }

    fn record_draw(&mut self, elements: &Range<u32>, instances: &Range<u32>) {
        if let Some(counts) = &mut self.counts {
            counts.draw(
                u64::from(elements.end.saturating_sub(elements.start)),
                u64::from(instances.end.saturating_sub(instances.start)),
            );
        }
    }
}

pub(crate) struct RecordedComputePass<'a> {
    trace: Option<crate::rdg::Recorded>,
    pass: deferred::Compute<'a>,
    counts: Option<PassCommands>,
}

impl RecordedComputePass<'_> {
    pub(crate) fn set_kernel_group(&mut self, group: std::sync::Arc<crate::rdg::KernelGroup>) {
        self.pass.set_kernel_group(group);
    }
    pub fn set_bind_group<'b, BG>(&mut self, index: u32, group: BG, offsets: &[u32])
    where
        Option<&'b wgpu::BindGroup>: From<BG>,
    {
        self.pass
            .set_bind_group(index, Option::<&'b wgpu::BindGroup>::from(group), offsets);
    }

    pub fn set_pipeline(&mut self, pipeline: &wgpu::ComputePipeline) {
        self.pass.set_pipeline(pipeline);
    }

    pub fn dispatch_workgroups_indirect(&mut self, buffer: &wgpu::Buffer, offset: u64) {
        if let Some(trace) = self.trace {
            trace.buffer(buffer, offset, 12, crate::rdg::Access::Indirect);
        }
        if let Some(counts) = &mut self.counts {
            counts.dispatch();
        }
        self.pass.dispatch_workgroups_indirect(buffer, offset);
    }
    pub fn dispatch_workgroups(&mut self, x: u32, y: u32, z: u32) {
        if let Some(counts) = &mut self.counts {
            counts.dispatch();
        }
        self.pass.dispatch_workgroups(x, y, z);
    }
}

pub(crate) fn render_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    descriptor: &wgpu::RenderPassDescriptor<'_>,
) -> RecordedRenderPass<'a> {
    let (counts, query) = observe_pass(
        ViewportPassKind::Render,
        descriptor.label,
        descriptor.timestamp_writes.is_none(),
    );
    let query = query.or_else(|| {
        if descriptor.timestamp_writes.is_none() {
            profile::next()
        } else {
            None
        }
    });
    let pass = if let Some((queries, begin)) = query {
        let mut descriptor = descriptor.clone();
        descriptor.timestamp_writes = Some(wgpu::RenderPassTimestampWrites {
            query_set: &queries,
            beginning_of_pass_write_index: Some(begin),
            end_of_pass_write_index: Some(begin + 1),
        });
        deferred::Render::new(encoder, &descriptor)
    } else {
        deferred::Render::new(encoder, descriptor)
    };
    RecordedRenderPass {
        trace: crate::rdg::record_raster(descriptor),
        pass,
        counts,
        bundle_commands: None,
    }
}

pub(crate) fn compute_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    descriptor: &wgpu::ComputePassDescriptor<'_>,
) -> RecordedComputePass<'a> {
    let (counts, query) = observe_pass(
        ViewportPassKind::Compute,
        descriptor.label,
        descriptor.timestamp_writes.is_none(),
    );
    let query = query.or_else(|| {
        if descriptor.timestamp_writes.is_none() {
            profile::next()
        } else {
            None
        }
    });
    let pass = if let Some((queries, begin)) = query {
        let mut descriptor = descriptor.clone();
        descriptor.timestamp_writes = Some(wgpu::ComputePassTimestampWrites {
            query_set: &queries,
            beginning_of_pass_write_index: Some(begin),
            end_of_pass_write_index: Some(begin + 1),
        });
        deferred::Compute::new(encoder, &descriptor)
    } else {
        deferred::Compute::new(encoder, descriptor)
    };
    RecordedComputePass {
        trace: crate::rdg::record_compute(descriptor.label),
        pass,
        counts,
    }
}
