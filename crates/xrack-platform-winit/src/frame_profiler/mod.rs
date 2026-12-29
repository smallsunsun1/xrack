use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use xrack_runtime::{
    action_trace::Recorder,
    frame_profile::{self, Capture, Frame, Preparation},
};

/// Optional measurements attached to a native window run.
#[derive(Clone, Debug)]
pub struct FrameProfileOptions {
    /// Optional shared monotonic origin for host input and simulation samples.
    /// Supply a past instant from the same process as the window.
    pub origin: Option<Instant>,
    /// Set an output directory, or use XRACK_FRAME_PROFILE_DIR for quick captures.
    pub output: Option<PathBuf>,
    /// A frame above this duration retains the neighboring frame samples.
    pub frame_budget: Duration,
    /// Request native Metal presentation feedback on macOS.
    pub presentation: PresentationProfile,
}

impl Default for FrameProfileOptions {
    fn default() -> Self {
        Self {
            origin: None,
            output: None,
            frame_budget: Duration::from_micros(16_667),
            presentation: PresentationProfile::Disabled,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PresentationProfile {
    #[default]
    Disabled,
    Presented,
    /// Also sample when the GPU dependencies of the drawable have completed.
    PresentedAndGpu,
}

mod phases;
pub(crate) use phases::Phase;
mod stream;
#[cfg(target_os = "macos")]
pub(crate) use stream::Presented;
#[derive(Default)]
struct ObservedFrame {
    number: u64,
    // Input, update and render have separate budgets. A large list cannot
    // evict the click that triggered it, or all the later render events.
    events: [Vec<xrack_runtime::update_profile::Cause>; 3],
    truncated: bool,
    scene: [usize; 3],
}

impl ObservedFrame {
    fn write(&self, output: &mut impl Write) -> std::io::Result<()> {
        writeln!(
            output,
            "{},render,summary,,,,,,,{},{},{},{}",
            self.number,
            self.scene[0],
            self.scene[1],
            self.scene[2],
            u8::from(self.truncated)
        )?;
        for (phase, events) in ["input", "update", "render"].into_iter().zip(&self.events) {
            for event in events {
                write!(output, "{},{},{}", self.number, phase, event.kind)?;
                for value in [
                    Some(event.target.as_str()),
                    event.source.as_deref(),
                    event.before.as_deref(),
                    event.after.as_deref(),
                ] {
                    write!(
                        output,
                        ",\"{}\"",
                        value.unwrap_or_default().replace('"', "\"\"")
                    )?;
                }
                writeln!(
                    output,
                    ",{},{},,,,",
                    event.nanos.map(|n| n.to_string()).unwrap_or_default(),
                    event.bytes.map(|b| b.to_string()).unwrap_or_default()
                )?;
            }
        }
        Ok(())
    }
}

pub(crate) struct WindowProfiler {
    observed: std::collections::VecDeque<ObservedFrame>,
    stream: Option<stream::Stream>,
    phases: Option<phases::Clock>,
    directory: PathBuf,
    window_id: u64,
    started: Instant,
    capture: Capture,
    // Keep the native event, submission and drawable clocks joinable over
    // a full profile without changing the ordinary slow-frame CSV format.
    rendered: std::collections::VecDeque<WindowFrame>,
    gate_start: Option<Instant>,
    pso_start: Option<xrack_renderer_wgpu::PipelineActivity>,
    pub(crate) encoding: xrack_renderer_wgpu::EncodingSample,
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    pipeline: std::collections::VecDeque<crate::window_pipeline::Timing>,
    overlap: Scheduling,
    pass_capture: Option<(u64, u64, xrack_renderer_wgpu::GpuPassCapture)>,
    draws: u64,
    replay: [u64; 8],
    trace: [u64; 6],
    pub(crate) preparation: Preparation,
    pub(crate) actions: Recorder,
}

#[derive(Default)]
struct Scheduling {
    redraw_at_us: Option<u64>,
    gate_us: u64,
    drawable_us: Option<u64>,
    prefetched: bool,
    drawable_wait_us: u64,
    input_defer_us: u64,
    input_overshoot_us: u64,
    prepare_ahead: bool,
    deferred: bool,
}
const TRACE_COLUMNS: &str = "ray_frames,ray_query_frames,path_frames,dlss_frames,dlss_rr_frames,ray_budget_skips,path_bounces";

fn trace_delta(last: &mut [u64; 6], stats: &xrack_renderer_wgpu::SceneDrawStats) -> [u64; 7] {
    let current = [
        stats.ray_frames,
        stats.ray_query_frames,
        stats.path_frames,
        stats.dlss_frames,
        stats.dlss_rr_frames,
        stats.ray_budget_skips,
    ];
    let mut result = [0; 7];
    for (out, (now, previous)) in result.iter_mut().zip(current.into_iter().zip(*last)) {
        *out = now.saturating_sub(previous);
    }
    // The configured bounce count persists in SceneDrawStats across
    // menus. Report it only on submissions containing an actual path pass.
    if result[2] != 0 {
        result[6] = stats.path_bounces.into();
    }
    *last = current;
    result
}

struct WindowFrame {
    trace: [u64; 7],
    scheduling: Scheduling,
    adaptation: [u64; 5],
    pipelines: xrack_renderer_wgpu::PipelineActivity,
    encoding: xrack_renderer_wgpu::EncodingSample,
    frame: Frame,
    surface: [u32; 2],
    raster: [u32; 2],
    samples: u32,
    forward_lights: u32,
    draws: u64,
    replay: [u64; 8],
}
impl WindowProfiler {
    pub(crate) fn new(options: FrameProfileOptions) -> Option<Self> {
        #[cfg(target_os = "ios")]
        let capture = std::env::var("XRACK_IOS_CAPTURE")
            .ok()
            .filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|id| std::env::temp_dir().join(format!("xrack-profile-{id}")));
        #[cfg(not(target_os = "ios"))]
        let capture = None;
        let directory = options.output.or(capture).or_else(|| {
            std::env::var_os("XRACK_FRAME_PROFILE_DIR")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
        })?;
        let budget_us = frame_profile::micros(options.frame_budget);
        static NEXT_WINDOW_ID: AtomicU64 = AtomicU64::new(1);
        let window_id = NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed);
        let now = Instant::now();
        let started = options
            .origin
            .filter(|origin| *origin <= now)
            .unwrap_or(now);
        let stream = stream::Stream::open(&directory, window_id);
        Some(Self {
            phases: stream.as_ref().map(|_| phases::Clock::new(started)),
            stream,
            directory,
            window_id,
            started,
            actions: Recorder::new(window_id, started),
            capture: Capture::new(budget_us),
            rendered: Default::default(),
            observed: Default::default(),
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            pipeline: Default::default(),
            overlap: Scheduling::default(),
            gate_start: None,
            pso_start: None,
            encoding: Default::default(),
            pass_capture: std::env::var("XRACK_GPU_PASS_INTERVAL")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|v| *v > 0)
                .map(|n| {
                    let burst = std::env::var("XRACK_GPU_PASS_BURST")
                        .ok()
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or(1)
                        .clamp(1, n);
                    (n, burst, Default::default())
                }),
            draws: 0,
            replay: [0; 8],
            trace: [0; 6],
            preparation: Preparation::default(),
        })
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn wait_for_gpu(&mut self, now: Instant) {
        self.gate_start.get_or_insert(now);
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn prepared_ahead(&mut self, deferred: bool) {
        self.overlap.prepare_ahead = true;
        self.overlap.deferred = deferred;
    }
    pub(crate) fn start_game_frame(&mut self, now: Instant, resumed: bool) {
        if !resumed {
            self.pso_start = Some(xrack_renderer_wgpu::PipelineActivity::current());
            self.overlap = Scheduling {
                redraw_at_us: Some(frame_profile::micros(
                    now.saturating_duration_since(self.started),
                )),
                ..Default::default()
            };
        }
        if let Some(since) = self.gate_start.take() {
            self.overlap.gate_us = frame_profile::micros(now.saturating_duration_since(since));
        }
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn input_timing(&mut self, (defer, overshoot): (Duration, Duration)) {
        self.overlap.input_defer_us = frame_profile::micros(defer);
        self.overlap.input_overshoot_us = frame_profile::micros(overshoot);
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn drawable_wait(&mut self, elapsed: std::time::Duration) {
        self.overlap.drawable_wait_us = frame_profile::micros(elapsed);
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn drawable(&mut self, time_us: u64, prefetched: bool) {
        self.overlap.drawable_us = Some(time_us);
        self.overlap.prefetched = prefetched;
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn presentation(
        &self,
    ) -> (
        xrack_runtime::action_trace::PresentedFrameTiming,
        Option<Presented>,
    ) {
        let number = self.next_frame().1;
        (
            self.actions.presented_frame(number),
            self.stream.as_ref().map(|s| s.presentation(number)),
        )
    }
    pub(crate) fn arm_pass_capture(&mut self, renderer: &mut xrack_renderer_wgpu::Renderer) {
        // Ordinary desktop windows also encode 3D passes on the UI thread.
        // A paced game may already have started its counter before acquisition.
        self.pso_start
            .get_or_insert_with(xrack_renderer_wgpu::PipelineActivity::current);
        if let Some((every, burst, capture)) = &self.pass_capture {
            let frame = self.next_frame().1;
            // Keep contiguous pairs for cross-frame analysis without tracing
            // every submission. A zero interval clears an earlier request.
            let due = frame.saturating_sub(1) % *every < *burst;
            capture.sample(renderer, frame, u64::from(due));
        }
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    pub(crate) fn pipeline_complete(&mut self, timing: crate::window_pipeline::Timing) {
        if let Some(r) = self
            .rendered
            .back_mut()
            .filter(|r| r.frame.number == timing.frame)
        {
            let actual =
                frame_profile::micros(timing.presented.saturating_duration_since(self.started));
            if let Some(lag) = &mut r.frame.input_to_submit_us {
                *lag = lag.saturating_add(actual.saturating_sub(r.frame.at_us));
            }
            r.frame.at_us = actual;
            r.pipelines.requests += timing.pipelines.requests;
            r.pipelines.creations += timing.pipelines.creations;
            r.pipelines.request_ns += timing.pipelines.request_ns;
            r.pipelines.creation_ns += timing.pipelines.creation_ns;
            r.pipelines.ui_group_hits += timing.pipelines.ui_group_hits;
            r.pipelines.ui_group_builds += timing.pipelines.ui_group_builds;
        }
        if self.pipeline.len() == 4096 {
            self.pipeline.pop_front();
        }
        self.pipeline.push_back(timing);
    }
    pub(crate) fn observe(
        &mut self,
        phase: &str,
        sample: &xrack_runtime::update_profile::UpdateSample,
    ) {
        let number = self.next_frame().1;
        if self.observed.back().is_none_or(|f| f.number != number) {
            if self.observed.len() == 240 {
                self.observed.pop_front();
            }
            self.observed.push_back(ObservedFrame {
                number,
                ..Default::default()
            });
        }
        let Some(frame) = self.observed.back_mut() else {
            return;
        };
        let events = &mut frame.events[match phase {
            "input" => 0,
            "update" => 1,
            _ => 2,
        }];
        let left = 96usize.saturating_sub(events.len());
        frame.truncated |= sample.causes_truncated || sample.causes.len() > left;
        events.extend(sample.causes.iter().take(left).cloned());
        frame.scene[0] += sample.scene_compared;
        frame.scene[1] += sample.scene_reused;
        frame.scene[2] += sample.scene_reconciled;
    }

    pub(crate) fn next_frame(&self) -> (u64, u64) {
        (self.window_id, self.capture.next_number())
    }

    pub(crate) fn submit(
        &mut self,
        mut frame: Frame,
        at: Instant,
        surface: [u32; 2],
        stats: xrack_renderer_wgpu::SceneDrawStats,
    ) {
        let intervals = self.phases.as_ref().map(|c| c.finish(at));
        frame.preparation = std::mem::take(&mut self.preparation);
        frame.at_us = frame_profile::micros(at.duration_since(self.started));
        let frame = self.capture.record(frame);
        if self.rendered.len() == 4096 {
            self.rendered.pop_front();
        }
        // Reading existing host counters does not enable command inspection,
        // which would itself turn off Render Bundle replay.
        let replay = [
            stats.shaded_bundle_candidates,
            stats.shaded_bundle_hits,
            stats.animated_bundle_hits,
            stats.bundled_shaded_draws,
            stats.shared_depth_draws,
            stats.shared_shadow_ranges,
            stats.gpu_material_ranges_saved,
            stats.scene_depth_pyramids,
        ];
        self.rendered.push_back(WindowFrame {
            trace: trace_delta(&mut self.trace, &stats),
            encoding: std::mem::take(&mut self.encoding),
            pipelines: self
                .pso_start
                .take()
                .map(|s| xrack_renderer_wgpu::PipelineActivity::current().since(s))
                .unwrap_or_default(),
            scheduling: std::mem::take(&mut self.overlap),
            adaptation: [
                stats.scale_samples,
                stats.scale_feedback_ns,
                stats.scale_presentations,
                stats.scale_switches,
                stats.motion_reconstruction_frames,
            ],
            replay: std::array::from_fn(|i| replay[i].saturating_sub(self.replay[i])),
            frame,
            surface,
            raster: stats.last_raster_size,
            samples: stats.last_sample_count,
            forward_lights: stats.last_forward_lights,
            draws: stats.color_draws.saturating_sub(self.draws),
        });
        if let (Some(stream), Some(record), Some(intervals)) =
            (&self.stream, self.rendered.back(), intervals)
        {
            stream.submit(record, intervals);
        }
        self.draws = stats.color_draws;
        self.replay = replay;
        self.actions.submit(frame.number);
        frame_profile::submitted(self.window_id, frame);
    }
}

impl Drop for WindowProfiler {
    fn drop(&mut self) {
        if self.capture.next_number() == 1 {
            return;
        }
        let path = self.directory.join(format!(
            "window-{}-{}.csv",
            std::process::id(),
            self.window_id
        ));
        let save = || {
            fs::create_dir_all(&self.directory)?;
            let mut output = BufWriter::new(File::create(&path)?);
            self.capture.write_csv(&mut output)?;
            output.flush()?;
            let mut actions = BufWriter::new(File::create(path.with_extension("actions.csv"))?);
            self.actions.write_csv(&mut actions)?;
            actions.flush()?;
            if !self.observed.is_empty() {
                let mut out = BufWriter::new(File::create(path.with_extension("causes.csv"))?);
                writeln!(
                    out,
                    "frame,phase,kind,target,source,before,after,nanos,bytes,compared,reused,reconciled,truncated"
                )?;
                for sample in &self.observed {
                    if sample.number < self.next_frame().1 {
                        sample.write(&mut out)?;
                    }
                }
                out.flush()?;
            }
            let mut renders = BufWriter::new(File::create(path.with_extension("render.csv"))?);
            writeln!(
                renders,
                "frame,at_us,revision,width,height,raster_width,raster_height,samples,draws,prepare_us,acquire_us,draw_us,input_to_submit_us,shaded_candidates,shaded_hits,animated_hits,bundled_draws,shared_depth_draws,shared_shadow_ranges,merged_ranges,depth_pyramids,redraw_at_us,gate_us,drawable_us,prefetched,scale_samples,scale_feedback_ns,scale_presentations,scale_switches,motion_reconstruction_frames,pipeline_requests,pipeline_creations,pipeline_ns,creation_ns,ui_group_hits,ui_group_builds,forward_lights,{},prepare_ahead,deferred,drawable_wait_us,input_defer_us,input_overshoot_us,{TRACE_COLUMNS}",
                xrack_renderer_wgpu::EncodingSample::COLUMNS
            )?;
            for r in &self.rendered {
                let f = r.frame;
                write!(
                    renders,
                    "{},{},{},{},{},{},{},{},{},{},{},{},{}",
                    f.number,
                    f.at_us,
                    f.revision,
                    r.surface[0],
                    r.surface[1],
                    r.raster[0],
                    r.raster[1],
                    r.samples,
                    r.draws,
                    f.preparation.micros,
                    f.acquire_us,
                    f.draw_us,
                    f.input_to_submit_us
                        .map_or_else(String::new, |v| v.to_string())
                )?;
                for value in r.replay {
                    write!(renders, ",{}", value)?;
                }
                let s = &r.scheduling;
                let optional = |v: Option<u64>| v.map(|n| n.to_string()).unwrap_or_default();
                write!(
                    renders,
                    ",{},{},{},{}",
                    optional(s.redraw_at_us),
                    s.gate_us,
                    optional(s.drawable_us),
                    u8::from(s.prefetched)
                )?;
                for value in r.adaptation {
                    write!(renders, ",{}", value)?;
                }
                let metrics = r.pipelines;
                write!(
                    renders,
                    ",{},{},{},{},{},{},{},{},{},{},{},{},{}",
                    metrics.requests,
                    metrics.creations,
                    metrics.request_ns,
                    metrics.creation_ns,
                    metrics.ui_group_hits,
                    metrics.ui_group_builds,
                    r.forward_lights,
                    r.encoding,
                    u8::from(s.prepare_ahead),
                    u8::from(s.deferred),
                    s.drawable_wait_us,
                    s.input_defer_us,
                    s.input_overshoot_us
                )?;
                for count in r.trace {
                    write!(renders, ",{count}")?;
                }
                writeln!(renders)?;
            }
            renders.flush()?;
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            if !self.pipeline.is_empty() {
                let mut stream = BufWriter::new(File::create(path.with_extension("pipeline.csv"))?);
                writeln!(
                    stream,
                    "frame,handoff_us,render_start_us,queue_submit_us,present_submit_us,next_prepare_start_us,next_prepare_end_us,overlap_us,worker_canvases,worker_passes,worker_quads,worker_uploads,deferred_redraws,pressure_us"
                )?;
                let us =
                    |at: Instant| frame_profile::micros(at.saturating_duration_since(self.started));
                for t in &self.pipeline {
                    let (start, end) = t
                        .next_prepare
                        .map(|(a, b)| (us(a).to_string(), us(b).to_string()))
                        .unwrap_or_default();
                    writeln!(
                        stream,
                        "{},{},{},{},{},{start},{end},{},{},{},{},{},{},{}",
                        t.frame,
                        us(t.handed_off),
                        us(t.render_start),
                        us(t.submitted),
                        us(t.presented),
                        frame_profile::micros(t.overlap()),
                        t.work.packets,
                        t.work.passes,
                        t.work.quads,
                        t.work.uploads,
                        t.deferred_redraws,
                        t.profile().pressure_us
                    )?;
                }
                stream.flush()?;
            }
            let mut timeline = BufWriter::new(File::create(path.with_extension("timeline.csv"))?);
            self.actions.write_timeline_csv(&mut timeline)?;
            timeline.flush()?;
            if let Some((_, _, capture)) = &self.pass_capture {
                capture.write_ui_csv(BufWriter::new(File::create(
                    path.with_extension("ui-gpu.csv"),
                )?))?;
                capture.write_timeline(BufWriter::new(File::create(
                    path.with_extension("gpu.csv"),
                )?))?;
                capture.write_csv(BufWriter::new(File::create(
                    path.with_extension("passes.csv"),
                )?))?;
            }
            std::io::Result::Ok(())
        };
        if let Err(error) = save() {
            eprintln!("XRack frame profile {}: {error}", path.display());
        }
    }
}

#[test]
fn path_receipts_are_per_submission_and_never_reuse_menu_counters() {
    let mut last = [0; 6];
    let mut stats = xrack_renderer_wgpu::SceneDrawStats {
        ray_frames: 1,
        ray_query_frames: 1,
        path_frames: 1,
        path_bounces: 3,
        dlss_frames: 1,
        dlss_rr_frames: 1,
        ..Default::default()
    };
    assert_eq!(trace_delta(&mut last, &stats), [1, 1, 1, 1, 1, 0, 3]);
    assert_eq!(trace_delta(&mut last, &stats), [0; 7]);
    stats.dlss_frames += 1;
    assert_eq!(trace_delta(&mut last, &stats), [0, 0, 0, 1, 0, 0, 0]);
    assert_eq!(trace_delta(&mut last, &Default::default()), [0; 7]);
}
