use crate::{
    Property, component::dynamic_children::component_handle_cutoff,
    scene::canvas::CanvasFrameDeliveryScope,
};
use std::{
    cell::{Cell, OnceCell},
    collections::BTreeMap,
    fmt,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use web_time::Instant;

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerCommand {
    Start,
    Stop,
    Restart,
}

impl TimerCommand {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "start" => Self::Start,
            "stop" => Self::Stop,
            "restart" => Self::Restart,
            _ => return None,
        })
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerConfig(TimerSchedule);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimerSchedule {
    Interval {
        period: Duration,
        repeat: bool,
        triggered_on_start: bool,
    },
    Frame,
    HiddenFrame,
    Fixed {
        rate: u32,
        max_steps: u32,
        scale: u32,
        initial_tick: i64,
    },
}

// Keep substep arithmetic integral so the accumulated fraction does not drift.
const GAME_SCALE_ONE: u32 = 1 << 16;
const FIXED_STEP_DENOMINATOR: u128 = 1_000_000_000 * GAME_SCALE_ONE as u128;

impl TimerConfig {
    pub const DEFAULT_GAME_RATE: i64 = 60;
    pub const DEFAULT_GAME_MAX_STEPS: i64 = 4;
    pub const DEFAULT_GAME_TIME_SCALE: f64 = 1.0;

    pub fn new(milliseconds: i64, repeat: bool, triggered_on_start: bool) -> Option<Self> {
        (milliseconds > 0).then(|| {
            Self(TimerSchedule::Interval {
                period: Duration::from_millis(milliseconds.min(i64::from(u32::MAX)) as u64),
                repeat,
                triggered_on_start,
            })
        })
    }

    pub fn frame() -> Self {
        Self(TimerSchedule::Frame)
    }

    pub fn hidden_frame() -> Self {
        Self(TimerSchedule::HiddenFrame)
    }

    pub fn fixed_step(steps_per_second: i64, max_steps_per_frame: i64) -> Self {
        Self::scaled_fixed_step(
            steps_per_second,
            max_steps_per_frame,
            Self::DEFAULT_GAME_TIME_SCALE,
        )
    }

    fn scale_units(scale: f64) -> u32 {
        if scale.is_finite() {
            (scale.clamp(0.0, 64.0) * f64::from(GAME_SCALE_ONE)).round() as u32
        } else {
            0
        }
    }

    pub fn quantized_scale(scale: f64) -> f64 {
        f64::from(Self::scale_units(scale)) / f64::from(GAME_SCALE_ONE)
    }

    pub fn scaled_fixed_step(
        steps_per_second: i64,
        max_steps_per_frame: i64,
        time_scale: f64,
    ) -> Self {
        let scale = Self::scale_units(time_scale);
        Self(TimerSchedule::Fixed {
            rate: steps_per_second.clamp(1, 1000) as u32,
            max_steps: max_steps_per_frame.clamp(1, 64) as u32,
            scale,
            initial_tick: 0,
        })
    }

    pub fn with_initial_tick(mut self, tick: i64) -> Self {
        if let TimerSchedule::Fixed { initial_tick, .. } = &mut self.0 {
            *initial_tick = tick.max(0);
        }
        self
    }

    fn preserves_fixed_clock(self, next: Self) -> bool {
        match (self.0, next.0) {
            (
                TimerSchedule::Fixed {
                    rate,
                    max_steps,
                    initial_tick,
                    ..
                },
                TimerSchedule::Fixed {
                    rate: next_rate,
                    max_steps: next_max_steps,
                    initial_tick: next_initial_tick,
                    ..
                },
            ) => {
                rate == next_rate
                    && max_steps == next_max_steps
                    && initial_tick == next_initial_tick
            }
            _ => false,
        }
    }

    pub fn try_read<E>(
        running: impl FnOnce() -> Result<bool, E>,
        interval: impl FnOnce() -> Result<i64, E>,
        repeat: impl FnOnce() -> Result<bool, E>,
        immediate: impl FnOnce() -> Result<bool, E>,
    ) -> Result<Option<Self>, E> {
        if !running()? {
            return Ok(None);
        }
        Ok(Self::new(interval()?, repeat()?, immediate()?))
    }

    pub fn read(
        running: impl FnOnce() -> bool,
        interval: impl FnOnce() -> i64,
        repeat: impl FnOnce() -> bool,
        immediate: impl FnOnce() -> bool,
    ) -> Option<Self> {
        Self::try_read(
            || Ok::<_, std::convert::Infallible>(running()),
            || Ok(interval()),
            || Ok(repeat()),
            || Ok(immediate()),
        )
        .unwrap_or_else(|error| match error {})
    }
}

#[doc(hidden)]
pub struct TimerSlot {
    key: u64,
    revision: Property<u64>,
    frame_clock: bool,
    fixed_progress: OnceCell<Rc<Property<i64>>>,
}

impl Default for TimerSlot {
    #[expect(
        clippy::expect_used,
        reason = "timer IDs must stay unique even if the counter reaches its limit"
    )]
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let key = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |key| {
                key.checked_add(1)
            })
            .expect("timer identities exhausted");
        Self {
            key,
            revision: Property::default(),
            frame_clock: false,
            fixed_progress: OnceCell::new(),
        }
    }
}

impl TimerSlot {
    pub fn frame() -> Self {
        Self {
            frame_clock: true,
            ..Self::default()
        }
    }

    pub fn fixed_tick(&self) -> i64 {
        self.fixed_progress.get_or_init(Rc::default).get(|| 0)
    }

    pub fn try_command<E>(
        &self,
        command: TimerCommand,
        running: impl FnOnce() -> Result<bool, E>,
        set_running: impl FnOnce(bool) -> Result<(), E>,
    ) -> Result<(), E> {
        let active = match command {
            TimerCommand::Start => running()?,
            TimerCommand::Restart => self.frame_clock && running()?,
            TimerCommand::Stop => return set_running(false),
        };
        if command == TimerCommand::Restart || !active {
            self.restart();
        }
        if active { Ok(()) } else { set_running(true) }
    }

    pub fn command(
        &self,
        command: TimerCommand,
        running: impl FnOnce() -> bool,
        set_running: impl FnOnce(bool),
    ) {
        self.try_command(
            command,
            || Ok::<_, std::convert::Infallible>(running()),
            |value| {
                set_running(value);
                Ok(())
            },
        )
        .unwrap_or_else(|error| match error {})
    }

    pub fn revision(&self) -> u64 {
        self.revision.get(|| 0)
    }

    #[expect(
        clippy::expect_used,
        reason = "timer revision IDs must stay unique even if the counter reaches its limit"
    )]
    pub fn restart(&self) {
        self.revision.set(
            self.revision()
                .checked_add(1)
                .expect("timer revision exhausted"),
        );
    }

    /// Check the scheduled revision and configuration across reactive reads.
    pub fn try_tick_is_current<E>(
        &self,
        tick: &TimerTick,
        config: impl FnOnce() -> Result<Option<TimerConfig>, E>,
    ) -> Result<bool, E> {
        crate::property::watch_reads(|reads| {
            Ok(self.revision() == tick.revision
                && config()? == Some(tick.config)
                && !reads.changed())
        })
    }

    pub fn tick_is_current(
        &self,
        tick: &TimerTick,
        config: impl FnOnce() -> Option<TimerConfig>,
    ) -> bool {
        self.try_tick_is_current(tick, || Ok::<_, std::convert::Infallible>(config()))
            .unwrap_or_else(|error| match error {})
    }

    pub fn try_deliver<E>(
        &self,
        tick: &TimerTick,
        config: impl FnOnce() -> Result<Option<TimerConfig>, E>,
        stop: impl FnOnce() -> Result<(), E>,
        triggered: impl FnOnce() -> Result<(), E>,
    ) -> Result<bool, E> {
        if !self.try_tick_is_current(tick, config)? {
            return Ok(false);
        }
        if tick.completed {
            stop()?;
        }
        if let TimerSchedule::Fixed { .. } = tick.config.0
            && let Some(frame) = tick.frame
        {
            self.fixed_progress
                .get_or_init(Rc::default)
                .set_if_changed(frame.current_frame);
        }
        triggered()?;
        Ok(true)
    }

    pub fn deliver(
        &self,
        tick: &TimerTick,
        config: impl FnOnce() -> Option<TimerConfig>,
        stop: impl FnOnce(),
        triggered: impl FnOnce(),
    ) -> bool {
        self.try_deliver(
            tick,
            || Ok::<_, std::convert::Infallible>(config()),
            || {
                stop();
                Ok(())
            },
            || {
                triggered();
                Ok(())
            },
        )
        .unwrap_or_else(|error| match error {})
    }

    pub fn register(
        &self,
        config: TimerConfig,
        deliver: impl Fn(TimerTick) -> bool + 'static,
    ) -> TimerRegistration {
        TimerRegistration {
            key: self.key,
            config,
            revision: self.revision(),
            deliver: Rc::new(deliver),
            fixed_progress: matches!(config.0, TimerSchedule::Fixed { .. })
                .then(|| self.fixed_progress.get_or_init(Rc::default).clone()),
        }
    }
}

/// A nonvisual registration with a stable identity and a weak component callback.
#[doc(hidden)]
#[derive(Clone)]
pub struct TimerRegistration {
    key: u64,
    revision: u64,
    config: TimerConfig,
    deliver: Rc<dyn Fn(TimerTick) -> bool>,
    fixed_progress: Option<Rc<Property<i64>>>,
}

impl TimerRegistration {
    pub fn accepts_visibility(&self, visible: bool) -> bool {
        visible != (self.config.0 == TimerSchedule::HiddenFrame)
    }

    /// Capture this registration using a frame clock sample supplied by the host.
    pub fn frame_delivery(&self, frame: FrameTick) -> Option<TimerDelivery> {
        self.frame_delivery_at(frame, component_handle_cutoff())
    }

    fn frame_delivery_at(&self, frame: FrameTick, cutoff: i64) -> Option<TimerDelivery> {
        matches!(
            self.config.0,
            TimerSchedule::Frame | TimerSchedule::HiddenFrame
        )
        .then(|| self.frame_tick_delivery(frame, cutoff))
    }

    fn frame_tick_delivery(&self, frame: FrameTick, cutoff: i64) -> TimerDelivery {
        TimerDelivery {
            registration: self.clone(),
            completed: false,
            frame: Some(frame),
            canvas_frame_cutoff: Some(cutoff),
            fixed_tick: None,
            interpolation: None,
        }
    }
}

impl fmt::Debug for TimerRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimerRegistration")
            .field("key", &self.key)
            .field("revision", &self.revision)
            .field("config", &self.config)
            .finish()
    }
}

impl PartialEq for TimerRegistration {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.revision == other.revision && self.config == other.config
    }
}

/// One sample from the host's frame clock. Times are in seconds.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct FrameTick {
    pub frame_time: f64,
    pub elapsed_time: f64,
    pub current_frame: i64,
}

#[doc(hidden)]
pub struct TimerTick {
    pub config: TimerConfig,
    pub revision: u64,
    pub completed: bool,
    pub frame: Option<FrameTick>,
}

#[doc(hidden)]
pub struct TimerDelivery {
    registration: TimerRegistration,
    completed: bool,
    frame: Option<FrameTick>,
    canvas_frame_cutoff: Option<i64>,
    fixed_tick: Option<Rc<Cell<i64>>>,
    interpolation: Option<f64>,
}

thread_local! {
    static STEP_FRACTION:Cell<Option<f64>>=const{Cell::new(None)};
    static MERGE_PRESENTATION:Cell<bool>=const{Cell::new(false)};
}

/// Fraction of the next fixed step already accumulated on this display
/// frame. Available only inside the final fixed-step callback of a batch.
/// Use for visual interpolation, never to advance the simulation.
pub fn current_step_interpolation() -> Option<f64> {
    STEP_FRACTION.get()
}

/// Opt the current final fixed step into a shared scene refresh with its
/// companion FrameAnimation. Use only for a stable clock pair when the
/// animation samples model state and never needs intermediate layout.
/// Other callbacks, catch-up steps and ordinary timers keep their barriers.
pub fn coalesce_frame_presentation() {
    if STEP_FRACTION.get().is_some() {
        MERGE_PRESENTATION.set(true);
    }
}

impl TimerDelivery {
    pub fn fire(self) -> bool {
        self.fire_inner().0
    }

    fn fire_inner(self) -> (bool, bool) {
        struct Restore(Option<f64>, bool);
        impl Drop for Restore {
            fn drop(&mut self) {
                STEP_FRACTION.set(self.0);
                MERGE_PRESENTATION.set(self.1);
            }
        }
        let _restore = Restore(
            STEP_FRACTION.replace(self.interpolation),
            MERGE_PRESENTATION.replace(false),
        );
        let _canvas_frame = self
            .canvas_frame_cutoff
            .map(CanvasFrameDeliveryScope::enter);
        let fired = (self.registration.deliver)(TimerTick {
            config: self.registration.config,
            revision: self.registration.revision,
            completed: self.completed,
            frame: self.frame,
        });
        if fired && let (Some(tick), Some(frame)) = (self.fixed_tick, self.frame) {
            tick.set(frame.current_frame);
        }
        (fired, MERGE_PRESENTATION.get())
    }
}

struct Entry {
    registration: TimerRegistration,
    deadline: Option<Instant>,
    initial_trigger: bool,
}

#[derive(Default)]
struct FrameClock {
    last: Option<Instant>,
    elapsed: Duration,
    index: i64,
    fixed_fraction: u64,
    fixed_tick: Option<Rc<Cell<i64>>>,
}

impl FrameClock {
    fn for_registration(registration: &TimerRegistration) -> Self {
        let TimerSchedule::Fixed { initial_tick, .. } = registration.config.0 else {
            return Self::default();
        };
        if let Some(progress) = &registration.fixed_progress {
            progress.set_if_changed(initial_tick);
        }
        Self {
            fixed_tick: Some(Rc::new(Cell::new(initial_tick))),
            ..Self::default()
        }
    }

    fn delta(&mut self, now: Instant) -> Option<Duration> {
        if self.last.is_some_and(|last| now <= last) {
            return None;
        }
        Some(
            self.last
                .replace(now)
                .map_or(Duration::ZERO, |last| now.duration_since(last)),
        )
    }

    fn sample(&mut self, now: Instant) -> Option<FrameTick> {
        let delta = self.delta(now)?;
        self.elapsed = self.elapsed.saturating_add(delta);
        self.index = self.index.saturating_add(1);
        Some(FrameTick {
            frame_time: delta.as_secs_f64(),
            elapsed_time: self.elapsed.as_secs_f64(),
            current_frame: self.index,
        })
    }

    fn rescale(&mut self) {
        self.last = None;
        // A new scale starts a new delivery batch without resetting game time.
        if let Some(tick) = &self.fixed_tick {
            self.fixed_tick = Some(Rc::new(Cell::new(tick.get())));
        }
    }

    fn fixed_steps(
        &mut self,
        now: Instant,
        rate: u32,
        max_steps: u32,
        scale: u32,
    ) -> impl Iterator<Item = (FrameTick, Rc<Cell<i64>>)> + use<> {
        let steps = if scale == 0 {
            0
        } else {
            self.delta(now).map_or(0, |delta| {
                let elapsed = delta.as_nanos() * u128::from(rate) * u128::from(scale)
                    + u128::from(self.fixed_fraction);
                self.fixed_fraction = (elapsed % FIXED_STEP_DENOMINATOR) as u64;
                (elapsed / FIXED_STEP_DENOMINATOR).min(u128::from(max_steps)) as u32
            })
        };
        let delivered = self.fixed_tick.get_or_insert_with(Rc::default).clone();
        let first = delivered.get();
        let steps = steps.min(u32::try_from(i64::MAX - first).unwrap_or(u32::MAX));
        (1..=steps).map(move |offset| {
            let tick = first.saturating_add(i64::from(offset));
            let frame = FrameTick {
                frame_time: 1.0 / f64::from(rate),
                elapsed_time: tick as f64 / f64::from(rate),
                current_frame: tick,
            };
            (frame, delivered.clone())
        })
    }
}

struct FrameEntry {
    registration: TimerRegistration,
    clock: FrameClock,
}

/// A clock-driven queue. The host supplies time and synchronizes active registrations.
#[doc(hidden)]
#[derive(Default)]
pub struct TimerQueue {
    entries: BTreeMap<u64, Entry>,
    frames: BTreeMap<u64, FrameEntry>,
}

impl TimerQueue {
    pub fn sync<'a>(
        &mut self,
        now: Instant,
        registrations: impl IntoIterator<Item = &'a TimerRegistration>,
    ) {
        let mut previous = std::mem::take(&mut self.entries);
        let mut previous_frames = std::mem::take(&mut self.frames);
        for registration in registrations {
            let TimerSchedule::Interval {
                period,
                triggered_on_start,
                ..
            } = registration.config.0
            else {
                let clock = previous_frames.remove(&registration.key).map_or_else(
                    || FrameClock::for_registration(registration),
                    |old| {
                        let mut clock = old.clock;
                        if old.registration != *registration {
                            if old.registration.revision != registration.revision
                                || !old
                                    .registration
                                    .config
                                    .preserves_fixed_clock(registration.config)
                            {
                                return FrameClock::for_registration(registration);
                            }
                            clock.rescale();
                        }
                        clock
                    },
                );
                self.frames.insert(
                    registration.key,
                    FrameEntry {
                        registration: registration.clone(),
                        clock,
                    },
                );
                continue;
            };
            let old = previous.remove(&registration.key);
            let entry =
                if let Some(old) = old.as_ref().filter(|old| old.registration == *registration) {
                    Entry {
                        registration: registration.clone(),
                        deadline: old.deadline,
                        initial_trigger: old.initial_trigger,
                    }
                } else {
                    let initial_trigger = triggered_on_start
                        && old.is_none_or(|old| old.registration.revision != registration.revision);
                    let deadline = if initial_trigger {
                        Some(now)
                    } else {
                        now.checked_add(period)
                    };
                    Entry {
                        registration: registration.clone(),
                        deadline,
                        initial_trigger,
                    }
                };
            self.entries.insert(registration.key, entry);
        }
    }

    pub fn has_frame_animations(&self) -> bool {
        self.frames
            .values()
            .any(|entry| match entry.registration.config.0 {
                TimerSchedule::Fixed { scale, .. } => {
                    scale != 0
                        && entry
                            .clock
                            .fixed_tick
                            .as_ref()
                            .is_none_or(|tick| tick.get() < i64::MAX)
                }
                _ => true,
            })
    }

    /// A second poll after waiting for a drawable is safe only for fixed
    /// clocks. Frame animations are delivered once per display frame.
    pub fn fixed_step_due(&self, now: Instant) -> bool {
        let mut due = false;
        for entry in self.frames.values() {
            let TimerSchedule::Fixed { rate, scale, .. } = entry.registration.config.0 else {
                return false;
            };
            if scale == 0
                || entry
                    .clock
                    .fixed_tick
                    .as_ref()
                    .is_none_or(|tick| tick.get() == i64::MAX)
            {
                continue;
            }
            if let Some(last) = entry.clock.last {
                let elapsed = now.saturating_duration_since(last).as_nanos();
                let remaining = FIXED_STEP_DENOMINATOR - u128::from(entry.clock.fixed_fraction);
                due |= elapsed >= remaining.div_ceil(u128::from(rate) * u128::from(scale));
            }
        }
        due
    }

    /// Time to the next fixed tick across the active clocks. Keep the same
    /// fractional accumulator and scale as FrameClock::fixed_steps.
    pub fn next_game_step(&self) -> Option<Duration> {
        self.frames
            .values()
            .filter_map(|entry| {
                let TimerSchedule::Fixed { rate, scale, .. } = entry.registration.config.0 else {
                    return None;
                };
                if scale == 0 || entry.clock.fixed_tick.as_ref()?.get() == i64::MAX {
                    return None;
                }
                let remaining = FIXED_STEP_DENOMINATOR - u128::from(entry.clock.fixed_fraction);
                let nanos = remaining.div_ceil(u128::from(rate) * u128::from(scale));
                Some(Duration::from_nanos(nanos as u64))
            })
            .min()
    }

    /// Active game clocks in registration order, including clocks held at scale zero.
    pub fn game_clocks(&self) -> impl Iterator<Item = (i64, u32, f64)> + '_ {
        self.frames.values().filter_map(|entry| {
            let TimerSchedule::Fixed { rate, scale, .. } = entry.registration.config.0 else {
                return None;
            };
            Some((
                entry.clock.fixed_tick.as_ref()?.get(),
                rate,
                f64::from(scale) / f64::from(GAME_SCALE_ONE),
            ))
        })
    }

    /// Move an existing timer schedule between manual time and wall time.
    /// Interval timers retain their remaining delay and fixed clocks keep
    /// both their tick and their accumulated fraction.
    pub fn rebase_time(&mut self, from: Instant, to: Instant) {
        for entry in self.entries.values_mut() {
            entry.deadline = entry
                .deadline
                .and_then(|deadline| to.checked_add(deadline.saturating_duration_since(from)));
        }
        self.set_frame_baselines(to);
    }

    /// Include clocks newly registered during a manual pause in the next step.
    pub fn set_frame_baselines(&mut self, at: Instant) {
        for entry in self.frames.values_mut() {
            entry.clock.last = Some(at);
        }
    }

    /// Capture the frame's eligible registrations before invoking handlers.
    pub fn frame_deliveries(&mut self, now: Instant) -> Vec<TimerDelivery> {
        let cutoff = component_handle_cutoff();
        let mut deliveries = Vec::new();
        for entry in self.frames.values_mut() {
            match entry.registration.config.0 {
                TimerSchedule::Fixed {
                    rate,
                    max_steps,
                    scale,
                    ..
                } => {
                    let first = deliveries.len();
                    deliveries.extend(entry.clock.fixed_steps(now, rate, max_steps, scale).map(
                        |(step, tick)| {
                            let mut delivery = entry.registration.frame_tick_delivery(step, cutoff);
                            delivery.fixed_tick = Some(tick);
                            delivery
                        },
                    ));
                    if let Some(last) = deliveries[first..].last_mut() {
                        last.interpolation =
                            Some(entry.clock.fixed_fraction as f64 / FIXED_STEP_DENOMINATOR as f64);
                    }
                }
                _ => {
                    if let Some(frame) = entry.clock.sample(now) {
                        deliveries.extend(entry.registration.frame_delivery_at(frame, cutoff));
                    }
                }
            }
        }
        deliveries
    }

    /// Fire at most one opted-in pair. The slot validates the live running
    /// binding, revision and configuration again when the second callback fires.
    pub fn fire_frame_group(
        &self,
        first: TimerDelivery,
        rest: &mut std::iter::Peekable<impl Iterator<Item = TimerDelivery>>,
        can_merge: impl FnOnce() -> bool,
    ) -> bool {
        if !self.frame_delivery_is_current(&first) {
            return false;
        }
        let (fired, requested) = first.fire_inner();
        if fired
            && requested
            && self.frames.len() == 2
            && rest.peek().is_some_and(|d| {
                matches!(d.registration.config.0, TimerSchedule::Frame)
                    && self.frame_delivery_is_current(d)
            })
            && can_merge()
            && let Some(second) = rest.next()
        {
            second.fire();
        }
        fired
    }

    // A previous handler can stop, restart or remove another animation.
    pub fn frame_delivery_is_current(&self, delivery: &TimerDelivery) -> bool {
        self.frames
            .get(&delivery.registration.key)
            .is_some_and(|entry| {
                entry.registration == delivery.registration
                    && delivery.fixed_tick.as_ref().is_none_or(|tick| {
                        entry
                            .clock
                            .fixed_tick
                            .as_ref()
                            .is_some_and(|active| Rc::ptr_eq(active, tick))
                    })
            })
    }

    /// Suspend frame timing while the host has no visible drawable.
    pub fn reset_frame_baselines(&mut self) {
        for entry in self.frames.values_mut() {
            entry.clock.last = None;
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.entries
            .values()
            .filter_map(|entry| entry.deadline)
            .min()
    }

    pub fn next_due(&mut self, now: Instant) -> Option<TimerDelivery> {
        let entry = self
            .entries
            .values_mut()
            .filter(|entry| entry.deadline.is_some_and(|deadline| deadline <= now))
            .min_by_key(|entry| entry.deadline)?;
        let deadline = entry.deadline?;
        let TimerSchedule::Interval { period, repeat, .. } = entry.registration.config.0 else {
            return None;
        };
        let completed = !entry.initial_trigger && !repeat;
        entry.initial_trigger = false;
        entry.deadline = if completed {
            None
        } else {
            // Missed periods coalesce. The next deadline stays on the original cadence.
            let remainder = (now.duration_since(deadline).as_nanos() % period.as_nanos()) as u64;
            now.checked_add(period - Duration::from_nanos(remainder))
        };
        Some(TimerDelivery {
            registration: entry.registration.clone(),
            completed,
            frame: None,
            canvas_frame_cutoff: None,
            fixed_tick: None,
            interpolation: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn frame_delivery_uses_frame_time_and_keeps_interval_deadlines_separate() {
        use std::cell::Cell;

        let start = Instant::now();
        let interval_slot = TimerSlot::default();
        let frame_slot = TimerSlot::frame();
        let timed = interval_slot.register(TimerConfig::new(20, true, false).unwrap(), |_| true);
        let last = Rc::new(Cell::<Option<FrameTick>>::new(None));
        let register = || {
            let last = last.clone();
            frame_slot.register(TimerConfig::frame(), move |tick| {
                last.set(tick.frame);
                true
            })
        };
        let mut queue = TimerQueue::default();
        let original = register();
        queue.sync(start, [&timed, &original]);
        assert_eq!(queue.deadline(), Some(start + Duration::from_millis(20)));
        assert!(queue.next_due(start).is_none());
        let mut batch = queue.frame_deliveries(start);
        assert!(queue.frame_delivery_is_current(&batch[0]));
        assert!(batch.pop().unwrap().fire());
        assert!(queue.frame_deliveries(start).is_empty());
        let first = last.get().unwrap();
        assert_eq!(
            (first.frame_time, first.elapsed_time, first.current_frame),
            (0.0, 0.0, 1)
        );

        let later = start + Duration::from_millis(12);
        queue.sync(later, [&timed, &register()]);
        assert!(queue.frame_deliveries(later).pop().unwrap().fire());
        let second = last.get().unwrap();
        assert_eq!(
            (second.frame_time, second.elapsed_time, second.current_frame),
            (0.012, 0.012, 2)
        );
        queue.reset_frame_baselines();
        let restored = start + Duration::from_secs(3);
        assert!(queue.frame_deliveries(restored).pop().unwrap().fire());
        let restored_sample = last.get().unwrap();
        assert_eq!(
            (
                restored_sample.frame_time,
                restored_sample.elapsed_time,
                restored_sample.current_frame
            ),
            (0.0, 0.012, 3)
        );

        let due = queue
            .frame_deliveries(restored + Duration::from_millis(16))
            .pop()
            .unwrap();
        frame_slot.command(
            TimerCommand::Restart,
            || true,
            |_| panic!("restart replaced running binding"),
        );
        queue.sync(restored, [&timed, &register()]);
        assert!(!queue.frame_delivery_is_current(&due));
        assert!(queue.frame_deliveries(restored).pop().unwrap().fire());
        assert_eq!(last.get().unwrap().current_frame, 1);
        queue.sync(restored, [&timed]);
        assert!(!queue.has_frame_animations());
    }

    #[test]
    fn only_opted_in_pairs_merge_and_recheck_the_live_animation() {
        fn run(opt_in: bool, barrier: bool, stop: bool) -> (usize, Vec<i64>) {
            let start = Instant::now();
            let game = TimerSlot::frame();
            let animation = Rc::new(TimerSlot::frame());
            let enabled = Rc::new(Cell::new(true));
            let values = Rc::new(RefCell::new(vec![]));
            let out = values.clone();
            let active = enabled.clone();
            let fixed = game.register(TimerConfig::fixed_step(20, 4), move |tick| {
                out.borrow_mut().push(tick.frame.unwrap().current_frame);
                if opt_in {
                    coalesce_frame_presentation();
                }
                if stop {
                    active.set(false);
                }
                true
            });
            let out = values.clone();
            let slot = animation.clone();
            let frame = animation.register(TimerConfig::frame(), move |tick| {
                slot.deliver(
                    &tick,
                    || enabled.get().then(TimerConfig::frame),
                    || {},
                    || out.borrow_mut().push(-1),
                )
            });
            let mut queue = TimerQueue::default();
            queue.sync(start, [&fixed, &frame]);
            queue.set_frame_baselines(start);
            let mut batch = queue
                .frame_deliveries(start + Duration::from_millis(100))
                .into_iter()
                .peekable();
            let mut publications = 0;
            while let Some(first) = batch.next() {
                publications += usize::from(queue.fire_frame_group(first, &mut batch, || !barrier));
            }
            (publications, values.take())
        }
        assert_eq!(run(false, false, false), (3, vec![1, 2, -1]));
        assert_eq!(run(true, false, false), (2, vec![1, 2, -1]));
        assert_eq!(run(true, true, false), (3, vec![1, 2, -1]));
        assert_eq!(run(true, false, true), (2, vec![1, 2]));
    }
    #[test]
    fn fixed_step_retry_respects_fraction_pause_and_frame_animations() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let clock = TimerSlot::frame();
        let register =
            |scale| clock.register(TimerConfig::scaled_fixed_step(100, 4, scale), |_| true);
        let frame = TimerSlot::frame().register(TimerConfig::frame(), |_| true);
        let mut queue = TimerQueue::default();
        queue.sync(start, [&register(0.5)]);
        queue.set_frame_baselines(start);
        assert!(queue.frame_deliveries(at(12)).is_empty());
        assert!(!queue.fixed_step_due(at(19)));
        assert!(queue.fixed_step_due(at(20)));
        assert_eq!(queue.frame_deliveries(at(20)).len(), 1);
        assert!(!queue.fixed_step_due(at(20)));
        queue.sync(at(20), [&register(0.5), &frame]);
        assert!(!queue.fixed_step_due(at(40)));
        queue.sync(at(40), [&register(0.0)]);
        assert!(!queue.fixed_step_due(at(60)));
    }

    #[test]
    fn fixed_clock_keeps_delivered_ticks_and_fraction_when_paused_or_rescaled() {
        let start = Instant::now();
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        let slot = TimerSlot::frame();
        let ticks = Rc::new(RefCell::new(Vec::new()));
        let register = |scale| {
            let ticks = ticks.clone();
            slot.register(TimerConfig::scaled_fixed_step(10, 4, scale), move |tick| {
                let frame = tick.frame.unwrap();
                ticks
                    .borrow_mut()
                    .push((frame.current_frame, frame.frame_time));
                true
            })
        };
        let mut queue = TimerQueue::default();
        queue.sync(at(0), [&register(1.0)]);
        assert!(queue.frame_deliveries(at(0)).is_empty());

        let mut batch = queue.frame_deliveries(at(350)).into_iter();
        assert_eq!(batch.len(), 3);
        assert!(batch.next().unwrap().fire());

        queue.sync(at(350), [&register(0.0)]);
        assert!(!queue.has_frame_animations());
        assert!(queue.frame_deliveries(at(2000)).is_empty());
        queue.sync(at(2500), [&register(1.0)]);
        assert!(queue.has_frame_animations());
        for pending in batch {
            assert!(!queue.frame_delivery_is_current(&pending));
        }
        assert!(queue.frame_deliveries(at(2500)).is_empty());
        assert!(queue.frame_deliveries(at(2550)).pop().unwrap().fire());

        queue.sync(at(2550), [&register(2.0)]);
        assert!(queue.frame_deliveries(at(2550)).is_empty());
        for step in queue.frame_deliveries(at(2650)) {
            assert!(step.fire());
        }
        assert_eq!(&*ticks.borrow(), &[(1, 0.1), (2, 0.1), (3, 0.1), (4, 0.1)]);
    }

    #[test]
    fn only_final_step_sees_the_remainder_and_nested_callbacks_restore_it() {
        let start = Instant::now();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let samples = seen.clone();
        let fixed = TimerSlot::frame();
        let animation = TimerSlot::frame();
        let nested = animation.register(TimerConfig::frame(), |_| {
            assert_eq!(current_step_interpolation(), None);
            true
        });
        let mut queue = TimerQueue::default();
        let registration =
            fixed.register(TimerConfig::scaled_fixed_step(20, 3, 0.5), move |tick| {
                let fraction = current_step_interpolation();
                samples.borrow_mut().push(fraction);
                nested.frame_delivery(tick.frame.unwrap()).unwrap().fire();
                assert_eq!(current_step_interpolation(), fraction);
                true
            });
        queue.sync(start, [&registration]);
        queue.set_frame_baselines(start);
        for d in queue.frame_deliveries(start + Duration::from_millis(425)) {
            d.fire();
            assert_eq!(current_step_interpolation(), None);
        }
        assert_eq!(seen.borrow().as_slice(), &[None, None, Some(0.25)]);
    }
    #[test]
    fn restored_fixed_tick_invalidates_the_old_batch_and_resumes_from_the_seed() {
        let start = Instant::now();
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        let slot = Rc::new(TimerSlot::frame());
        let config = Rc::new(Cell::new(
            TimerConfig::fixed_step(10, 4).with_initial_tick(20),
        ));
        let samples = Rc::new(RefCell::new(Vec::new()));
        let register = || {
            let (clock, config, samples) = (slot.clone(), config.clone(), samples.clone());
            slot.register(config.get(), move |tick| {
                clock.deliver(
                    &tick,
                    || Some(config.get()),
                    || {},
                    || {
                        let frame = tick.frame.expect("fixed clock frame");
                        samples
                            .borrow_mut()
                            .push((clock.fixed_tick(), frame.elapsed_time));
                    },
                )
            })
        };
        let mut queue = TimerQueue::default();
        queue.sync(at(0), [&register()]);
        assert_eq!(slot.fixed_tick(), 20);
        assert!(queue.frame_deliveries(at(0)).is_empty());
        let mut old = queue.frame_deliveries(at(330)).into_iter();
        assert_eq!(old.len(), 3);
        assert!(old.next().unwrap().fire());
        assert_eq!(slot.fixed_tick(), 21);

        config.set(TimerConfig::scaled_fixed_step(10, 4, 0.0).with_initial_tick(5));
        queue.sync(at(330), [&register()]);
        assert_eq!(slot.fixed_tick(), 5);
        for delivery in old {
            assert!(!queue.frame_delivery_is_current(&delivery));
            assert!(!delivery.fire());
        }
        assert!(queue.frame_deliveries(at(1000)).is_empty());
        config.set(TimerConfig::fixed_step(10, 4).with_initial_tick(5));
        queue.sync(at(1100), [&register()]);
        assert!(queue.frame_deliveries(at(1100)).is_empty());
        assert!(queue.frame_deliveries(at(1200)).pop().unwrap().fire());
        assert_eq!(*samples.borrow(), [(21, 2.1), (6, 0.6)]);

        slot.restart();
        queue.sync(at(1250), [&register()]);
        assert_eq!(slot.fixed_tick(), 5);
        config.set(TimerConfig::fixed_step(10, 4).with_initial_tick(i64::MAX - 1));
        queue.sync(at(1250), [&register()]);
        assert!(queue.frame_deliveries(at(1250)).is_empty());
        let last = queue.frame_deliveries(at(1750));
        assert_eq!(last.len(), 1);
        assert!(last.into_iter().next().unwrap().fire());
        assert_eq!(slot.fixed_tick(), i64::MAX);
        assert!(!queue.has_frame_animations());
        assert!(queue.frame_deliveries(at(2000)).is_empty());
    }

    #[test]
    fn stepping_mixed_rates_preserves_partial_ticks_and_timer_delays_on_resume() {
        let start = Instant::now();
        let fast = TimerSlot::frame().register(TimerConfig::fixed_step(60, 4), |_| true);
        let slow =
            TimerSlot::frame().register(TimerConfig::scaled_fixed_step(60, 4, 0.5), |_| true);
        let paused = TimerSlot::frame()
            .register(TimerConfig::scaled_fixed_step(180, 4, 0.0), |_| {
                panic!("a game clock paused by the application must stay paused")
            });
        let interval =
            TimerSlot::default().register(TimerConfig::new(50, false, false).unwrap(), |_| true);
        let mut queue = TimerQueue::default();
        queue.sync(start, [&fast, &slow, &paused, &interval]);
        assert!(queue.frame_deliveries(start).is_empty());
        let mut now = start + Duration::from_millis(8);
        assert!(queue.frame_deliveries(now).is_empty());
        for (fast_tick, slow_tick) in [(1, 0), (2, 1)] {
            now += queue.next_game_step().unwrap();
            for delivery in queue.frame_deliveries(now) {
                assert!(delivery.fire());
            }
            assert_eq!(
                queue.game_clocks().collect::<Vec<_>>(),
                [(fast_tick, 60, 1.0), (slow_tick, 60, 0.5), (0, 180, 0.0)]
            );
        }
        assert_eq!(now - start, Duration::from_nanos(33_333_334));
        let resume = start + Duration::from_secs(10);
        queue.rebase_time(now, resume);
        assert!(queue.frame_deliveries(resume).is_empty());
        assert!(queue.next_due(resume).is_none());
        let step = queue.next_game_step().unwrap();
        assert_eq!(step, Duration::from_nanos(16_666_666));
        assert!(queue.next_due(resume + step).unwrap().fire());
        assert_eq!(queue.frame_deliveries(resume + step).len(), 1);
    }

    #[test]
    fn paused_game_clock_does_not_suspend_animation_time() {
        let wall = TimerSlot::frame();
        let game = TimerSlot::frame();
        let always = wall.register(TimerConfig::frame(), |tick| tick.frame.is_some());
        let paused = game.register(TimerConfig::scaled_fixed_step(60, 4, 0.0), |_| {
            panic!("paused game clock delivered a tick")
        });
        let now = Instant::now();
        let mut queue = TimerQueue::default();
        queue.sync(now, [&paused, &always]);
        assert!(queue.has_frame_animations());
        for frame in [now, now + Duration::from_secs(60)] {
            let samples = queue.frame_deliveries(frame);
            assert_eq!(samples.len(), 1);
            assert!(samples.into_iter().next().unwrap().fire());
        }
        assert_eq!(
            TimerConfig::fixed_step(60, 4),
            TimerConfig::scaled_fixed_step(60, 4, 1.0)
        );
        assert_eq!(
            TimerConfig::scaled_fixed_step(60, 4, -2.0),
            TimerConfig::scaled_fixed_step(60, 4, f64::NAN)
        );
        assert_eq!(
            TimerConfig::scaled_fixed_step(60, 4, 99.0),
            TimerConfig::scaled_fixed_step(60, 4, 64.0)
        );
    }

    #[test]
    fn late_periods_coalesce_without_moving_the_original_cadence() {
        let slot = TimerSlot::default();
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let config = TimerConfig::new(100, true, false).unwrap();
        let registration = slot.register(config, |tick| !tick.completed);
        let mut queue = TimerQueue::default();
        queue.sync(start, [&registration]);
        assert!(queue.next_due(at(352)).unwrap().fire());
        assert!(queue.next_due(at(352)).is_none());
        assert_eq!(queue.deadline(), Some(at(400)));
        queue.sync(at(365), [&registration]);
        assert_eq!(queue.deadline(), Some(at(400)));
        let faster = slot.register(TimerConfig::new(30, true, false).unwrap(), |_| true);
        queue.sync(at(372), [&faster]);
        assert_eq!(queue.deadline(), Some(at(402)));
        queue.sync(at(373), []);
        assert!(queue.deadline().is_none());
        queue.sync(at(800), [&faster]);
        assert_eq!(queue.deadline(), Some(at(830)));
    }

    #[test]
    fn immediate_single_shot_delivers_start_then_completion() {
        let slot = TimerSlot::default();
        let start = Instant::now();
        let config = TimerConfig::new(80, false, true).unwrap();
        let completed = Rc::new(RefCell::new(Vec::new()));
        let phases = completed.clone();
        let registration = slot.register(config, move |tick| {
            phases.borrow_mut().push(tick.completed);
            true
        });
        let mut queue = TimerQueue::default();
        queue.sync(start, [&registration]);
        assert!(queue.next_due(start).unwrap().fire());
        assert!(
            queue
                .next_due(start + Duration::from_millis(80))
                .unwrap()
                .fire()
        );
        assert_eq!(&*completed.borrow(), &[false, true]);
        queue.sync(start + Duration::from_millis(81), [&registration]);
        assert!(queue.deadline().is_none());
    }
}
