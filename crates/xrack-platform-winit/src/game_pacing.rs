//! Native game windows keep at most one or two frames outstanding.
//! While waiting for a slot the event loop continues handling input and
//! layout invalidations. With two slots, one CPU update can overlap retirement
//! of the oldest frame. Drawable acquisition and submission always wait.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct GameWindowOptions {
    /// 1 minimizes queueing. 2 lets the CPU prepare a frame while the GPU draws.
    pub max_frames_in_flight: u8,
    /// Allow next-frame preparation while the previous submission is in progress.
    /// Disable to sample control input closer to submission without reducing
    /// the number of outstanding GPU frames.
    pub prepare_ahead: bool,
    /// On uncapped, double-buffered Metal windows, estimate spare time
    /// from GPU completions and schedule input closer to submission.
    /// This takes precedence over prepare_ahead. Other modes ignore it.
    pub late_input: bool,
    /// Zero runs at display cadence. The simulation clock remains independent.
    pub frame_rate_limit: u16,
}

impl Default for GameWindowOptions {
    fn default() -> Self {
        Self {
            max_frames_in_flight: 2,
            prepare_ahead: true,
            late_input: false,
            frame_rate_limit: 0,
        }
    }
}
impl GameWindowOptions {
    #[cfg(any(
        test,
        not(any(target_os = "android", target_os = "ios", target_family = "wasm"))
    ))]
    pub(crate) fn overlaps_submission(self) -> bool {
        self.max_frames_in_flight == 2
            && self.frame_rate_limit == 0
            && self.prepare_ahead
            && !self.late_input
    }
    pub(crate) fn validate(self) -> Result<Self, String> {
        if !(1..=2).contains(&self.max_frames_in_flight) || self.frame_rate_limit > 1000 {
            return Err("game windows require 1–2 in-flight frames and a rate of 0–1000 Hz".into());
        }
        Ok(self)
    }
}

pub(crate) struct Pacer {
    period: Option<Duration>,
    next: Option<Instant>,
    #[cfg(target_os = "macos")]
    pub(crate) gate: Gate,
    #[cfg(target_os = "macos")]
    pub(crate) overlap: Overlap,
    #[cfg(target_os = "macos")]
    pub(crate) drawable: Option<super::metal_presentation::Waiting>,
    #[cfg(target_os = "macos")]
    pub(crate) scheduled: Option<super::metal_presentation::Pending>,
    #[cfg(target_os = "macos")]
    margin: Option<WakeMargin>,
}
impl Pacer {
    pub(crate) fn new(options: GameWindowOptions) -> Self {
        #[cfg(target_os = "macos")]
        let pipelined = options.max_frames_in_flight == 2 && options.frame_rate_limit == 0;
        #[cfg(target_os = "macos")]
        let prepare_ahead = options.overlaps_submission()
            && std::env::var_os("XRACK_GAME_PREPARE_AHEAD").is_none_or(|v| v != "0");
        #[cfg(target_os = "macos")]
        let mode = std::env::var("XRACK_GAME_PIPELINE").ok();
        #[cfg(target_os = "macos")]
        let auto = pipelined && matches!(mode.as_deref(), None | Some("auto" | "deadline"));
        Self {
            #[cfg(target_os = "macos")]
            // A deadline is issued only after repeated deep-queue feedback.
            // A missed refresh immediately releases it, even in auto mode.
            margin: (auto && mode.as_deref()!=Some("auto")).then(WakeMargin::default),
            #[cfg(target_os = "macos")]
            drawable: None,
            #[cfg(target_os="macos")]
            scheduled: None,
            #[cfg(target_os = "macos")]
            overlap: Overlap {
                auto,
                ..Default::default()
            },
            period: (options.frame_rate_limit != 0)
                .then(|| Duration::from_nanos(1_000_000_000 / u64::from(options.frame_rate_limit))),
            next: None,
            #[cfg(target_os = "macos")]
            gate: {
                let mut gate = Gate::new(options.max_frames_in_flight);
                gate.adaptive =
                    pipelined && std::env::var("XRACK_ADAPTIVE_PACING").map_or(auto, |v| v == "1");
                gate.phase = auto;
                gate.prepare_ahead = prepare_ahead;
                gate.input = (pipelined && options.late_input).then(InputClock::default);
                gate
            },
        }
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn prefetch_on_wait(&self, stable_surface: bool) -> bool {
        stable_surface
            && self.gate.input.is_some()
            && self.drawable.is_none()
            && self.scheduled.is_none()
    }
    pub(crate) fn sampled(&mut self, now: Instant) {
        let Some(period) = self.period else {
            #[cfg(target_os = "macos")]
            {
                let period = self.gate.interval(now);
                if period.is_none()
                    && let Some(margin) = &mut self.margin
                {
                    margin.reset();
                }
                self.next = period.map(|period| {
                    if let Some(margin) = &mut self.margin {
                        margin.sample(self.next, now, period)
                    } else if self.gate.phase {
                        phase_deadline(self.next, now, period)
                    } else {
                        now + period
                    }
                });
            }
            return;
        };
        // Do not accumulate scheduling error or replay missed deadlines.
        self.next = Some(
            self.next
                .filter(|&t| t <= now && now - t < period)
                .unwrap_or(now)
                + period,
        );
    }
    pub(crate) fn deadline(&self, now: Instant) -> Option<Instant> {
        let at = self.next?;
        #[cfg(target_os = "macos")]
        let at = self.margin.as_ref().map_or(at, |m| m.wake(at));
        (at > now).then_some(at)
    }
}

#[cfg(any(target_os = "macos", test))]
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
#[cfg(any(target_os = "macos", test))]
struct OnAvailable {
    limit: usize,
    start: Box<dyn FnOnce() + Send>,
}
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct Flight {
    pending: AtomicUsize,
    waiting: AtomicBool,
    completed_at: std::sync::Mutex<Option<Instant>>,
    cadence: std::sync::Mutex<Cadence>,
    armed: AtomicBool,
    ready: std::sync::Mutex<Option<OnAvailable>>,
}
#[cfg(any(target_os = "macos", test))]
impl Flight {
    fn take_job(&self, cancel: bool) -> Option<OnAvailable> {
        let mut job = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        // A delayed callback may see a newer request in the same generation.
        if !cancel && self.pending.load(Ordering::SeqCst) >= job.as_ref()?.limit {
            return None;
        }
        self.armed.store(false, Ordering::SeqCst);
        job.take()
    }

    fn dispatch(&self) {
        if self.armed.load(Ordering::SeqCst)
            && let Some(job) = self.take_job(false)
        {
            // Only enqueue onto the blocking pool here, never acquire the
            // layer in a command-buffer completion or under the job lock.
            (job.start)();
        }
    }
}

/// Match each new CPU update to the retirement of the frame immediately
/// before it. The forecast belongs to the window thread. Command-buffer
/// callbacks publish only a timestamp and never wait for the event loop.
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct InputClock {
    forecast: xrack_renderer_wgpu::OffscreenPacer,
    sampled: std::cell::Cell<Option<Instant>>,
    submitted: std::cell::Cell<Option<(Instant, Instant)>>,
    wake: InputWake,
}

/// A timed event loop wake can arrive later than its nominal deadline, in
/// particular when a game is obscured. Keep this separate from the display
/// clock and from waiting for a free GPU slot.
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct InputWake {
    requested: Option<(Instant, Instant)>,
    lead: Duration,
    timing: (Duration, Duration),
}
#[cfg(any(target_os = "macos", test))]
impl InputWake {
    fn arrive(&mut self, now: Instant, busy: bool) -> Option<Instant> {
        self.timing = Default::default();
        if let Some((start, due)) = self.requested {
            if busy && now < due {
                return Some(due);
            }
            self.requested = None;
            let late = now.saturating_duration_since(due);
            self.timing = (due - start, late);
            if late > Duration::from_millis(50) {
                self.lead = Duration::ZERO;
            } else if late > Duration::from_micros(1500) {
                // The regular cost forecast already budgets 1.5 ms of
                // jitter. Back off promptly on a coarse timer and recover
                // gradually even when no further wait can be issued.
                self.lead = self.lead.max(late.min(Duration::from_millis(16)));
                return None;
            }
        }
        self.lead = self.lead.saturating_sub(Duration::from_micros(75));
        None
    }
    fn defer(&mut self, now: Instant, target: Option<Instant>) -> Option<Instant> {
        let due = target?.checked_sub(self.lead)?;
        if due <= now {
            return None;
        }
        self.requested = Some((now, due));
        Some(due)
    }
}
#[cfg(any(target_os = "macos", test))]
impl InputClock {
    fn begin(&mut self, now: Instant, prior: Option<Instant>, pending: usize) -> Option<Instant> {
        let resuming = self.wake.requested.is_some();
        if let Some(early) = self.wake.arrive(now, pending == 1) {
            return Some(early);
        }
        if pending != 1 {
            self.submitted.take();
            self.forecast = Default::default();
        } else if let Some((start, submitted)) = self.submitted.take() {
            if let Some(retired) = prior.filter(|&v| v >= submitted && v <= now) {
                self.forecast.observe(start, submitted, retired);
            } else {
                self.forecast = Default::default();
            }
        }
        // An early compensated wake is the only timed wait for this sample.
        if !resuming && let Some(at) = self.wake.defer(now, self.forecast.input_deadline()) {
            return Some(at);
        }
        self.sampled.set(Some(now));
        None
    }
    fn submit(&self, now: Instant) {
        self.submitted
            .set(self.sampled.take().map(|start| (start, now)));
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) struct Gate {
    live: Arc<Flight>,
    input: Option<InputClock>,
    limit: usize,
    blocked_since: Option<Instant>,
    prepare_ahead: bool,
    // Only the callback result crosses the event loop. A resumed redraw
    // revalidates dirty state and size and never holds a surface texture.
    prepared: Option<bool>,
    phase: bool,
    adaptive: bool,
}
#[cfg(any(target_os = "macos", test))]
impl Gate {
    #[cfg(target_os = "macos")]
    pub(crate) fn input_timing(&self) -> (Duration, Duration) {
        self.input
            .as_ref()
            .map(|clock| clock.wake.timing)
            .unwrap_or_default()
    }
    fn new(n: u8) -> Self {
        Self {
            live: Arc::default(),
            input: None,
            limit: usize::from(n),
            blocked_since: None,
            prepare_ahead: false,
            prepared: None,
            phase: false,
            adaptive: false,
        }
    }
    /// Return (already sampled this tick, check capacity after preparation).
    /// Only the window thread submits. Capacity can increase but cannot
    /// decrease between these checks in the absence of a new submission.
    pub(crate) fn begin(
        &mut self,
        now: Instant,
        visible: bool,
    ) -> Result<(Option<bool>, bool), Instant> {
        if !visible {
            self.prepared = None;
        }
        if visible
            && self.prepare_ahead
            && self.prepared.is_none()
            && self.live.pending.load(Ordering::SeqCst) >= self.limit
        {
            return Ok((None, true));
        }
        if let Some(retry) = self.wait(now) {
            return Err(retry);
        }
        if let Some(clock) = &mut self.input {
            let pending = self.live.pending.load(Ordering::SeqCst);
            let prior = self
                .live
                .completed_at
                .try_lock()
                .ok()
                .and_then(|mut v| v.take());
            if !visible || self.prepared.is_some() {
                *clock = InputClock::default();
            } else if let Some(due) = clock.begin(now, prior, pending) {
                // An unexpectedly fast GPU releases the hold. Close the
                // same race as the capacity gate before yielding to winit.
                self.live.waiting.store(true, Ordering::SeqCst);
                if self.live.pending.load(Ordering::SeqCst) != 0 {
                    return Err(due);
                }
                self.live.waiting.store(false, Ordering::SeqCst);
                clock.begin(now, None, 0);
            }
        }
        Ok((self.prepared.take(), false))
    }

    /// The worker already owns the submitted frame. Hold the following
    /// callback result through both capacity waits and drawable wakeups.
    pub(crate) fn prepared_for_handoff(&mut self, ran: bool) {
        debug_assert!(self.prepare_ahead && self.prepared.is_none());
        self.prepared = Some(ran);
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn permits_handoff(&self) -> bool {
        self.prepare_ahead
    }

    pub(crate) fn after_prepare(&mut self, now: Instant, ran: bool) -> Option<Instant> {
        let retry = self.wait(now)?;
        self.prepared = Some(ran);
        Some(retry)
    }

    /// Register at most one prefetch per redraw. A completion racing the
    /// installation either takes the job or is observed by the second check.
    pub(crate) fn when_available(&self, job: impl FnOnce() + Send + 'static) -> bool {
        if self.live.pending.load(Ordering::SeqCst) < self.limit {
            job();
            return true;
        }
        let mut slot = self.live.ready.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return false;
        }
        *slot = Some(OnAvailable {
            limit: self.limit,
            start: Box::new(job),
        });
        self.live.armed.store(true, Ordering::SeqCst);
        drop(slot);
        if self.live.pending.load(Ordering::SeqCst) < self.limit {
            self.live.dispatch();
        }
        true
    }
    /// The second pending check closes the race with an asynchronous completion.
    /// If a layer is discarded by the compositor, retire its generation only.
    pub(crate) fn wait(&mut self, now: Instant) -> Option<Instant> {
        if self.live.pending.load(Ordering::SeqCst) >= self.limit {
            self.live.waiting.store(true, Ordering::SeqCst);
            if self.live.pending.load(Ordering::SeqCst) >= self.limit {
                let retry = *self.blocked_since.get_or_insert(now) + Duration::from_millis(250);
                if retry > now {
                    return Some(retry);
                }
                // The old generation can no longer make progress. Cancel
                // its work rather than starting a stale acquisition later.
                drop(self.live.take_job(true));
                self.live = Arc::default();
            }
        }
        self.live.waiting.store(false, Ordering::SeqCst);
        self.blocked_since = None;
        None
    }
    fn interval(&self, now: Instant) -> Option<Duration> {
        if !self.adaptive {
            return None;
        }
        let cadence = self.live.cadence.try_lock().ok()?;
        if self.phase {
            cadence.phase_interval(now)
        } else {
            cadence.interval(now)
        }
    }

    pub(crate) fn submit(&self) -> Ticket {
        if let Some(input) = &self.input {
            input.submit(Instant::now());
        }
        self.live.pending.fetch_add(1, Ordering::SeqCst);
        Ticket {
            live: self.live.clone(),
            completed: AtomicBool::new(false),
            input: self.input.is_some(),
            adaptive: self.adaptive,
        }
    }
}
#[cfg(any(target_os = "macos", test))]
impl Drop for Gate {
    fn drop(&mut self) {
        drop(self.live.take_job(true));
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) struct Ticket {
    live: Arc<Flight>,
    completed: AtomicBool,
    input: bool,
    adaptive: bool,
}
#[cfg(any(target_os = "macos", test))]
impl Ticket {
    pub(crate) fn presentation(&self) -> Option<DisplaySample> {
        self.adaptive
            .then(|| DisplaySample(Arc::downgrade(&self.live)))
    }

    pub(crate) fn complete(&self) -> bool {
        self.finish(self.input.then(Instant::now))
    }
    fn finish(&self, stamp: Option<Instant>) -> bool {
        if self.completed.swap(true, Ordering::SeqCst) {
            return false;
        }
        if self.input
            && let Ok(mut last) = self.live.completed_at.try_lock()
        {
            *last = stamp;
        }
        self.live.pending.fetch_sub(1, Ordering::SeqCst);
        self.live.dispatch();
        self.live.waiting.swap(false, Ordering::SeqCst)
    }
}
#[cfg(any(target_os = "macos", test))]
impl Drop for Ticket {
    fn drop(&mut self) {
        self.finish(None);
    }
}
// GPU completion frees a slot. Only drawable feedback can tell us
// whether submissions are accumulating in the display queue.
#[cfg(any(target_os = "macos", test))]
pub(crate) struct DisplaySample(std::sync::Weak<Flight>);

#[cfg(any(target_os = "macos", test))]
impl DisplaySample {
    pub(crate) fn record(&self, submitted: Instant, presented: Instant) {
        if let Some(live) = self.0.upgrade()
            && let Ok(mut cadence) = live.cadence.try_lock()
        {
            cadence.push(submitted, presented);
        }
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct Cadence {
    last: Option<Instant>,
    period: Duration,
    stable: u8,
    delay: Option<Duration>,
    last_good: Option<Instant>,
    target: Duration,
    confidence: u8,
    deep: u8,
    cooldown: u8,
}

#[cfg(any(target_os = "macos", test))]
impl Cadence {
    fn push(&mut self, submitted: Instant, presented: Instant) {
        let Some(lag) = presented.checked_duration_since(submitted) else {
            return;
        };
        if self.last.is_some_and(|last| presented <= last) {
            return;
        }
        let Some(last) = self.last.replace(presented) else {
            return;
        };
        let dt = presented - last;
        self.observe_phase(presented, dt, lag);
        // A missed vblank, mode change or long pause restores unrestricted
        // scheduling immediately. Relearn the period on consecutive samples.
        if !(Duration::from_millis(3)..=Duration::from_millis(34)).contains(&dt)
            || lag > Duration::from_millis(100)
        {
            self.period = Duration::ZERO;
            self.stable = 0;
            self.delay = None;
            return;
        }
        if self.period.abs_diff(dt) > self.period / 10 {
            self.period = dt;
            self.stable = 1;
            self.delay = None;
            return;
        }
        self.period = (self.period * 7 + dt) / 8;
        self.stable = self.stable.saturating_add(1);
        if self.stable < 6 || lag < self.period * 3 / 2 {
            self.delay = None;
        } else if lag > self.period * 9 / 4 {
            // Nudge only the next animation request. Do not block input or
            // stall the fixed-step simulation waiting for the compositor.
            self.delay = Some(self.period + (self.period / 20).min(Duration::from_micros(500)));
        } else if self.delay.is_some() {
            self.delay = Some(self.period);
        }
    }

    // Learn a display period independently from the submission rate. A
    // skipped refresh releases the deadline without immediately learning
    // half the refresh rate. Repeated skips can also signal a mode change.
    fn observe_phase(&mut self, at: Instant, dt: Duration, lag: Duration) {
        if !(Duration::from_millis(3)..=Duration::from_millis(34)).contains(&dt)
            || lag > Duration::from_millis(100)
        {
            self.confidence = 0;
            self.last_good = None;
            self.deep = 0;
            self.cooldown = 0;
            return;
        }
        if self.confidence > 0 && dt.abs_diff(self.target) > self.target / 12 {
            self.deep = 0;
            if self.confidence >= 6 && dt > self.target && self.cooldown < 3 {
                self.cooldown += 1;
                return;
            }
            self.confidence = 0;
        }
        self.target = if self.confidence == 0 {
            dt
        } else {
            (self.target * 7 + dt) / 8
        };
        self.last_good = Some(at);
        self.confidence = self.confidence.saturating_add(1);
        self.cooldown = 0;
        if lag > self.target * 9 / 4 {
            self.deep = self.deep.saturating_add(1);
        } else if lag < self.target * 3 / 2 {
            self.deep = 0;
        } else {
            self.deep = self.deep.min(3);
        }
    }

    fn phase_interval(&self, now: Instant) -> Option<Duration> {
        if self.confidence < 6
            || self.deep < 3
            || self.cooldown > 0
            || now.saturating_duration_since(self.last_good?) >= self.target * 4
        {
            return None;
        }
        // Preserve cadence. Adding a persistent 5% delay to every slot
        // makes a stable 120 Hz display miss one refresh in twenty.
        Some(self.target)
    }

    fn interval(&self, now: Instant) -> Option<Duration> {
        let last = self.last?;
        self.delay
            .filter(|_| now.saturating_duration_since(last) < self.period * 4)
    }
}

// The nominal deadline stays locked to the display period. Only the wake
// request is advanced, by the measured overshoot of recent timed wakes.
// Do not accumulate a fixed margin once per frame.
#[cfg(any(test, target_os = "macos"))]
#[derive(Default)]
struct WakeMargin {
    requested: std::cell::Cell<Option<Instant>>,
    lead: Duration,
}
#[cfg(any(test, target_os = "macos"))]
impl WakeMargin {
    fn reset(&mut self) {
        *self = Self::default();
    }
    fn wake(&self, nominal: Instant) -> Instant {
        let at = nominal.checked_sub(self.lead).unwrap_or(nominal);
        self.requested.set(Some(at));
        at
    }
    fn sample(&mut self, prior: Option<Instant>, now: Instant, period: Duration) -> Instant {
        let Some(previous) = prior.filter(|at| {
            now.saturating_duration_since(*at)
                .max(at.saturating_duration_since(now))
                < period / 4
        }) else {
            self.reset();
            return now + period;
        };
        if let Some(wake) = self.requested.take()
            && let Some(late) = now.checked_duration_since(wake)
            && late < period / 4
        {
            let estimate = late.min(period / 8).min(Duration::from_micros(900));
            self.lead = (self.lead * 3 + estimate) / 4;
            previous + period
        } else {
            // Input or a GPU completion, not an observed timed wake.
            phase_deadline(prior, now, period)
        }
    }
}

// Keep scheduler jitter from accumulating across many consecutive wakeups.
// Never catch up after a large stall or defer an early input redraw twice.
#[cfg(any(target_os = "macos", test))]
fn phase_deadline(previous: Option<Instant>, now: Instant, period: Duration) -> Instant {
    previous
        .filter(|t| *t <= now && now - *t < period / 4)
        .unwrap_or(now)
        + period
}

#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
pub(crate) struct Overlap {
    auto: bool,
    pressure: u8,
    active: bool,
}

#[cfg(any(target_os = "macos", test))]
impl Overlap {
    #[cfg(target_os = "macos")]
    pub(crate) fn desktop() -> Self {
        Self {
            auto: true,
            ..Default::default()
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.auto && self.active
    }

    // Measure actual nextDrawable duration, even while the wait is hidden
    // by animation and layout. Sampling just the residual wait oscillates.
    pub(crate) fn observe(&mut self, wait_us: u64) {
        if !self.auto {
            return;
        }
        if wait_us >= 100_000 {
            self.pressure = 0;
        } else if wait_us >= 4_000 {
            // A blocked drawable may arrive only once every few frames.
            // Observe the next twelve frames even after a single long wait.
            self.pressure = self.pressure.saturating_add(12).min(24);
        } else if wait_us >= 700 {
            self.pressure = self.pressure.saturating_add(4).min(24);
        } else if wait_us < 250 {
            self.pressure = self.pressure.saturating_sub(1);
        }
        if self.pressure >= 8 {
            self.active = true;
        }
        if self.pressure == 0 {
            self.active = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_timer_ignores_early_events_and_recovers_from_coarse_wakeups() {
        let mut wake = InputWake::default();
        let start = Instant::now();
        let ms = Duration::from_millis;
        let at = |t| start + ms(t);
        assert_eq!(wake.defer(start, Some(at(5))), Some(at(5)));
        assert_eq!(wake.arrive(at(1), true), Some(at(5)));
        assert_eq!(wake.arrive(at(16), false), None);
        assert_eq!(wake.timing, (ms(5), ms(11)));
        assert_eq!(wake.defer(at(20), Some(at(24))), None);
        for n in 1..=160 {
            assert_eq!(wake.arrive(at(n * 16 + 20), true), None);
        }
        assert_eq!(wake.lead, Duration::ZERO);
        assert!(wake.defer(at(3000), Some(at(3005))).is_some());
        assert_eq!(wake.arrive(at(3002), false), None);
        assert_eq!(wake.timing, (ms(5), Duration::ZERO));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn input_prediction_only_overrides_preparation_on_uncapped_two_slot_windows() {
        let base = GameWindowOptions::default();
        assert!(Pacer::new(base).gate.input.is_none());
        let late = GameWindowOptions {
            late_input: true,
            ..base
        };
        let pacer = Pacer::new(late);
        assert!(pacer.gate.input.is_some());
        assert!(!pacer.gate.prepare_ahead);
        assert!(pacer.prefetch_on_wait(true));
        assert!(!pacer.prefetch_on_wait(false));
        assert!(!Pacer::new(base).prefetch_on_wait(true));
        for (max_frames_in_flight, frame_rate_limit) in [(1, 0), (1, 60), (2, 60)] {
            let capped = Pacer::new(GameWindowOptions {
                max_frames_in_flight,
                frame_rate_limit,
                ..late
            });
            assert!(capped.gate.input.is_none());
            assert!(!capped.prefetch_on_wait(true));
            assert_eq!(capped.period.is_some(), frame_rate_limit != 0);
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn late_frame_can_request_a_drawable_without_sampling_or_taking_a_third_slot() {
        let mut pacer = Pacer::new(GameWindowOptions {
            late_input: true,
            ..Default::default()
        });
        let first = pacer.gate.submit();
        let second = pacer.gate.submit();
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(pacer.gate.begin(Instant::now(), true).is_err());
        assert!(pacer.prefetch_on_wait(true));
        assert!(pacer.gate.when_available(move || tx.send(()).unwrap()));
        assert!(rx.try_recv().is_err());
        first.complete();
        assert_eq!(rx.try_recv(), Ok(()));
        assert!(pacer.gate.input.as_ref().unwrap().sampled.get().is_none());
        let sample = Instant::now();
        assert_eq!(pacer.gate.begin(sample, true), Ok((None, false)));
        assert_eq!(
            pacer.gate.input.as_ref().unwrap().sampled.get(),
            Some(sample)
        );
        second.complete();
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn late_input_uses_only_completed_slots_and_recovers_after_a_pause() {
        let t = Instant::now();
        let at = |n| t + Duration::from_millis(n);
        let mut clock = InputClock::default();
        assert!(clock.begin(t, None, 0).is_none());
        clock.submit(at(4));
        assert!(clock.begin(at(4), None, 1).is_none());
        clock.submit(at(8));
        let mut latest = None;
        for i in 1..=23 {
            let completed = at(i * 16);
            let begin = match clock.begin(completed, Some(completed), 1) {
                None => completed,
                Some(deadline) => {
                    assert!(i >= 9);
                    assert!(
                        deadline > completed && deadline - completed < Duration::from_millis(12)
                    );
                    assert_eq!(clock.begin(completed, None, 1), Some(deadline));
                    assert!(clock.begin(deadline, None, 1).is_none());
                    latest = Some(deadline);
                    deadline
                }
            };
            clock.submit(begin + Duration::from_millis(4));
        }
        let next = at(24 * 16);
        assert!(latest.is_some());
        assert!(clock.begin(next, Some(next), 1).is_some());
        // Finishing early leaves no in-flight work to overlap.
        assert_eq!(
            clock.begin(next + Duration::from_micros(200), None, 0),
            None
        );
        assert!(clock.forecast.input_deadline().is_none());
        clock.submit(at(392));
        assert!(clock.begin(at(490), Some(at(490)), 1).is_none());
        assert!(clock.forecast.input_deadline().is_none());
    }
    #[test]
    fn a_cancelled_ticket_cannot_supply_gpu_timing_to_the_next_window() {
        let t = Instant::now();
        let mut gate = Gate::new(2);
        gate.input = Some(InputClock::default());
        gate.begin(t, true).unwrap();
        let frame = gate.submit();
        let stamp = t + Duration::from_millis(8);
        assert!(!frame.finish(Some(stamp)));
        assert_eq!(*gate.live.completed_at.lock().unwrap(), Some(stamp));
        // A second retirement or cancellation cannot rewrite a sample.
        assert!(!frame.complete());
        assert_eq!(*gate.live.completed_at.lock().unwrap(), Some(stamp));
        gate.begin(stamp, false).unwrap();
        drop(gate.submit());
        assert!(gate.live.completed_at.lock().unwrap().is_none());
        assert!(
            gate.input
                .as_ref()
                .unwrap()
                .forecast
                .input_deadline()
                .is_none()
        );
    }

    #[test]
    fn deadline_margin_learns_actual_overshoot_without_phase_drift() {
        let period = Duration::from_micros(8333);
        let start = Instant::now();
        let mut predictor = WakeMargin::default();
        let mut prior = start;
        for i in 1..=80 {
            let wake = predictor.wake(prior);
            let actual = wake + Duration::from_micros(450);
            prior = predictor.sample(Some(prior), actual, period);
            assert_eq!(prior, start + period * i);
            assert!(predictor.lead <= period / 8);
        }
        assert!(predictor.lead >= Duration::from_micros(440));
        let after = prior + period * 4;
        assert_eq!(predictor.sample(Some(prior), after, period), after + period);
        assert_eq!(predictor.lead, Duration::ZERO);
    }

    #[test]
    fn drawable_stalls_arm_a_bounded_prefetch_window() {
        let mut overlap = Overlap {
            auto: true,
            ..Default::default()
        };
        overlap.observe(15_000);
        for _ in 0..12 {
            assert!(overlap.active());
            overlap.observe(70);
        }
        assert!(!overlap.active());
        overlap.observe(15_000);
        overlap.observe(120_000);
        assert!(!overlap.active());
        let mut disabled = Overlap::default();
        disabled.observe(15_000);
        assert!(!disabled.active());
    }

    #[test]
    fn overlap_hysteresis_and_deadlines_do_not_drift() {
        let mut overlap = Overlap {
            auto: true,
            ..Default::default()
        };
        overlap.observe(1_000);
        assert!(!overlap.active());
        overlap.observe(1_000);
        assert!(overlap.active());
        for _ in 0..7 {
            overlap.observe(50);
        }
        assert!(overlap.active());
        overlap.observe(50);
        assert!(!overlap.active());
        let now = Instant::now();
        let slot = Duration::from_millis(8);
        assert_eq!(phase_deadline(Some(now), now + slot / 8, slot), now + slot);
        assert_eq!(
            phase_deadline(Some(now), now + slot * 4, slot),
            now + slot * 5
        );
        assert_eq!(phase_deadline(Some(now + slot), now, slot), now + slot);
    }

    #[test]
    fn steady_backlog_preserves_display_frequency() {
        let mut cadence = Cadence::default();
        let start = Instant::now();
        let tick = Duration::from_nanos(8_333_333);
        let mut next = None;
        for i in 0..250 {
            let at = start + tick * i;
            cadence.push(at, at + tick * 3);
            if i >= 6 {
                let now = at + tick * 3;
                let interval = cadence.phase_interval(now).unwrap();
                assert_eq!(interval, tick);
                next = Some(phase_deadline(next, now, interval));
                assert_eq!(next, Some(now + tick));
            }
        }
    }

    #[test]
    fn missed_refresh_does_not_halve_estimated_rate() {
        let mut cadence = Cadence::default();
        let start = Instant::now();
        let t = |n| start + Duration::from_millis(n);
        for i in 0..10 {
            cadence.push(t(i * 8), t(i * 8 + 24));
        }
        assert!(cadence.phase_interval(t(96)).is_some());
        cadence.push(t(88), t(112));
        assert!(cadence.phase_interval(t(112)).is_none());
        cadence.push(t(96), t(120));
        assert_eq!(cadence.target, Duration::from_millis(8));
        assert!(cadence.phase_interval(t(200)).is_none());
        for i in 0..12 {
            cadence.push(t(96 + i * 16), t(136 + i * 16));
        }
        assert_eq!(cadence.target, Duration::from_millis(16));
    }

    #[test]
    fn adaptive_pacing_needs_display_feedback_and_recovers_from_misses() {
        let start = Instant::now();
        let t = |ms| start + Duration::from_millis(ms);
        let mut gate = Gate::new(2);
        assert!(gate.submit().presentation().is_none());
        gate.adaptive = true;
        let sample = gate.submit().presentation().unwrap();
        for i in 0..6 {
            sample.record(t(i * 8), t(i * 8 + 24));
            assert!(gate.interval(t(i * 8 + 24)).is_none());
        }
        sample.record(t(48), t(72));
        assert_eq!(gate.interval(t(72)), Some(Duration::from_micros(8400)));
        sample.record(t(25), t(50));
        assert_eq!(gate.interval(t(73)), Some(Duration::from_micros(8400)));
        assert!(gate.interval(t(108)).is_none());
        sample.record(t(64), t(80));
        assert_eq!(gate.interval(t(80)), Some(Duration::from_millis(8)));
        sample.record(t(72), t(96));
        assert!(gate.interval(t(96)).is_none());
        for i in 0..12 {
            sample.record(t(96 + 8 * i), t(104 + 8 * i));
        }
        assert!(gate.interval(t(192)).is_none());
    }

    #[test]
    fn game_handoff_consumes_one_sample_after_worker_backpressure() {
        let opts = GameWindowOptions::default();
        assert!(opts.overlaps_submission());
        assert!(
            !GameWindowOptions {
                late_input: true,
                ..opts
            }
            .overlaps_submission()
        );
        assert!(
            !GameWindowOptions {
                prepare_ahead: false,
                ..opts
            }
            .overlaps_submission()
        );
        assert!(
            !GameWindowOptions {
                frame_rate_limit: 60,
                ..opts
            }
            .overlaps_submission()
        );
        assert!(
            !GameWindowOptions {
                max_frames_in_flight: 1,
                ..opts
            }
            .overlaps_submission()
        );
        let mut gate = Gate::new(2);
        gate.prepare_ahead = true;
        let now = Instant::now();
        let a = gate.submit();
        let _b = gate.submit();
        gate.prepared_for_handoff(true);
        assert!(gate.begin(now, true).is_err());
        assert!(a.complete());
        assert_eq!(gate.begin(now, true), Ok((Some(true), false)));
        assert_eq!(gate.begin(now, true), Ok((None, false)));
        gate.prepared_for_handoff(false);
        assert_eq!(gate.begin(now, false), Ok((None, false)));
    }

    #[test]
    fn prepare_one_tick_without_acquiring_a_third_slot() {
        let mut gate = Gate::new(2);
        gate.prepare_ahead = true;
        let t = Instant::now();
        let a = gate.submit();
        let b = gate.submit();
        assert_eq!(gate.begin(t, true), Ok((None, true)));
        assert!(gate.after_prepare(t, true).is_some());
        assert!(gate.begin(t, true).is_err());
        assert!(a.complete());
        assert_eq!(gate.begin(t, true), Ok((Some(true), false)));
        assert_eq!(gate.begin(t, true), Ok((None, false)));
        let c = gate.submit();
        assert_eq!(gate.begin(t, true), Ok((None, true)));
        // A completion during preparation incurs no sleep or extra wakeup.
        assert!(!b.complete());
        assert!(gate.after_prepare(t, false).is_none());
        let d = gate.submit();
        assert!(gate.after_prepare(t, false).is_some());
        assert!(gate.begin(t, false).is_err());
        assert!(c.complete());
        assert_eq!(gate.begin(t, true), Ok((None, false)));
        drop(d);
        let mut single = Gate::new(1);
        let ticket = single.submit();
        assert!(single.begin(t, true).is_err());
        assert!(ticket.complete());
    }

    #[test]
    fn drawable_job_uses_first_available_slot_once_and_expires_with_generation() {
        let mut gate = Gate::new(2);
        let a = gate.submit();
        let b = gate.submit();
        let (tx, rx) = std::sync::mpsc::channel();
        let first = tx.clone();
        assert!(gate.when_available(move || first.send(1).unwrap()));
        assert!(!gate.when_available(|| panic!("duplicate")));
        gate.live.dispatch();
        assert!(rx.try_recv().is_err());
        a.complete();
        b.complete();
        assert_eq!(rx.try_recv(), Ok(1));
        let a = gate.submit();
        let b = gate.submit();
        assert!(gate.when_available(move || tx.send(2).unwrap()));
        let deadline = gate.wait(Instant::now()).unwrap();
        assert!(gate.wait(deadline).is_none());
        drop((a, b));
        assert!(rx.try_recv().is_err());
        for _ in 0..32 {
            let (tx, rx) = std::sync::mpsc::channel();
            let a = gate.submit();
            let b = gate.submit();
            std::thread::scope(|s| {
                s.spawn(move || a.complete());
                assert!(gate.when_available(move || tx.send(3).unwrap()));
            });
            assert_eq!(rx.try_recv(), Ok(3));
            drop(b);
        }
    }

    #[test]
    fn wake_once_and_discard_stale_layer_feedback() {
        let mut gate = Gate::new(2);
        let now = Instant::now();
        let a = gate.submit();
        assert!(gate.wait(now).is_none());
        let b = gate.submit();
        let retry = gate.wait(now).unwrap();
        assert!(a.complete());
        assert!(!a.complete());
        assert!(gate.wait(now).is_none());
        let c = gate.submit();
        assert!(gate.wait(now).is_some());
        assert!(gate.wait(retry).is_none());
        let d = gate.submit();
        let e = gate.submit();
        drop((b, c));
        assert!(gate.wait(retry).is_some());
        assert!(d.complete());
        assert!(!e.complete());
        assert!(gate.wait(retry).is_none());
    }
    #[test]
    fn cap_animation_without_replaying_stalls() {
        let mut p = Pacer::new(GameWindowOptions {
            frame_rate_limit: 100,
            ..Default::default()
        });
        let now = Instant::now();
        let t = |n| now + Duration::from_millis(n);
        p.sampled(now);
        assert_eq!(p.deadline(t(9)), Some(t(10)));
        assert_eq!(p.deadline(t(10)), None);
        p.sampled(t(13));
        assert_eq!(p.deadline(t(13)), Some(t(20)));
        p.sampled(t(80));
        assert_eq!(p.deadline(t(81)), Some(t(90)));
        assert!(
            GameWindowOptions {
                max_frames_in_flight: 0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
