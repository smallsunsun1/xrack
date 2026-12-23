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
pub(crate) struct WindowProfiler {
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
struct WindowFrame {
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
    pub(crate) fn arm_pass_capture(&self, renderer: &mut xrack_renderer_wgpu::Renderer) {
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
            let mut renders = BufWriter::new(File::create(path.with_extension("render.csv"))?);
            writeln!(
                renders,
                "frame,at_us,revision,width,height,raster_width,raster_height,samples,draws,prepare_us,acquire_us,draw_us,input_to_submit_us,shaded_candidates,shaded_hits,animated_hits,bundled_draws,shared_depth_draws,shared_shadow_ranges,merged_ranges,depth_pyramids,redraw_at_us,gate_us,drawable_us,prefetched,scale_samples,scale_feedback_ns,scale_presentations,scale_switches,motion_reconstruction_frames,pipeline_requests,pipeline_creations,pipeline_ns,creation_ns,ui_group_hits,ui_group_builds,forward_lights,{},prepare_ahead,deferred,drawable_wait_us,input_defer_us,input_overshoot_us",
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
                writeln!(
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
            }
            renders.flush()?;
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            if !self.pipeline.is_empty() {
                let mut stream = BufWriter::new(File::create(path.with_extension("pipeline.csv"))?);
                writeln!(
                    stream,
                    "frame,handoff_us,render_start_us,queue_submit_us,present_submit_us,next_prepare_start_us,next_prepare_end_us,overlap_us,worker_canvases,worker_passes,worker_quads,worker_uploads"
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
                        "{},{},{},{},{},{start},{end},{},{},{},{},{}",
                        t.frame,
                        us(t.handed_off),
                        us(t.render_start),
                        us(t.submitted),
                        us(t.presented),
                        frame_profile::micros(t.overlap()),
                        t.work.packets,
                        t.work.passes,
                        t.work.quads,
                        t.work.uploads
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
