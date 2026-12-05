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

pub(crate) struct WindowProfiler {
    directory: PathBuf,
    window_id: u64,
    started: Instant,
    capture: Capture,
    pub(crate) preparation: Preparation,
    pub(crate) actions: Recorder,
}

impl WindowProfiler {
    pub(crate) fn new(options: FrameProfileOptions) -> Option<Self> {
        let directory = options.output.or_else(|| {
            std::env::var_os("XRACK_FRAME_PROFILE_DIR")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
        })?;
        let budget_us = frame_profile::micros(options.frame_budget);
        static NEXT_WINDOW_ID: AtomicU64 = AtomicU64::new(1);
        let window_id = NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed);
        let started = Instant::now();
        Some(Self {
            directory,
            window_id,
            started,
            actions: Recorder::new(window_id, started),
            capture: Capture::new(budget_us),
            preparation: Preparation::default(),
        })
    }

    pub(crate) fn next_frame(&self) -> (u64, u64) {
        (self.window_id, self.capture.next_number())
    }

    pub(crate) fn submit(&mut self, mut frame: Frame, at: Instant) {
        frame.preparation = std::mem::take(&mut self.preparation);
        frame.at_us = frame_profile::micros(at.duration_since(self.started));
        let frame = self.capture.record(frame);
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
            let mut timeline = BufWriter::new(File::create(path.with_extension("timeline.csv"))?);
            self.actions.write_timeline_csv(&mut timeline)?;
            timeline.flush()
        };
        if let Err(error) = save() {
            eprintln!("XRack frame profile {}: {error}", path.display());
        }
    }
}
