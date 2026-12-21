//! Native game windows keep at most one or two frames outstanding.
//! While waiting for a slot the event loop continues handling input and
//! layout invalidations. With two slots, one CPU update can overlap retirement
//! of the oldest frame. Drawable acquisition and submission always wait.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct GameWindowOptions {
    /// 1 minimizes queueing. 2 lets the CPU prepare a frame while the GPU draws.
    pub max_frames_in_flight: u8,
    /// On macOS, allow CPU preparation while both GPU slots are occupied.
    /// Disable to sample control input closer to submission without reducing
    /// the number of outstanding GPU frames.
    pub prepare_ahead: bool,
    /// Zero runs at display cadence. The simulation clock remains independent.
    pub frame_rate_limit: u16,
}

impl Default for GameWindowOptions {
    fn default() -> Self {
        Self {
            max_frames_in_flight: 2,
            prepare_ahead: true,
            frame_rate_limit: 0,
        }
    }
}
impl GameWindowOptions {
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
        let prepare_ahead = pipelined
            && options.prepare_ahead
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
                gate
            },
        }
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

#[cfg(any(target_os = "macos", test))]
pub(crate) struct Gate {
    live: Arc<Flight>,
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
    fn new(n: u8) -> Self {
        Self {
            live: Arc::default(),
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
        Ok((self.prepared.take(), false))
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
        self.live.pending.fetch_add(1, Ordering::SeqCst);
        Ticket {
            live: self.live.clone(),
            completed: AtomicBool::new(false),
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
    adaptive: bool,
}
#[cfg(any(target_os = "macos", test))]
impl Ticket {
    pub(crate) fn presentation(&self) -> Option<DisplaySample> {
        self.adaptive
            .then(|| DisplaySample(Arc::downgrade(&self.live)))
    }

    pub(crate) fn complete(&self) -> bool {
        if self.completed.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.live.pending.fetch_sub(1, Ordering::SeqCst);
        self.live.dispatch();
        self.live.waiting.swap(false, Ordering::SeqCst)
    }
}
#[cfg(any(target_os = "macos", test))]
impl Drop for Ticket {
    fn drop(&mut self) {
        self.complete();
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
