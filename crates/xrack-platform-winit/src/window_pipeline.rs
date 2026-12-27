//! At most one submitted drawable per window may outlive the UI sync point.
//! The producer owns every component, layout and callback. The consumer owns
//! only the detached encoder, its GPU resources and the drawable.
use crate::{UserEvent, WindowEvents};
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Receiver},
    },
    time::Instant,
};
use xrack_renderer_wgpu::Renderer;
use xrack_runtime::update_profile::WorkerProfile;

const RUNNING: u8 = 0;
const WAITING: u8 = 1;
const COMPLETE: u8 = 2;

/// One signal per handoff. The event owns this token so a late wake cannot
/// release a different submission, including after a surface replacement.
#[derive(Default)]
pub(crate) struct SubmissionSignal {
    state: AtomicU8,
    wake: OnceLock<WindowEvents>,
}

impl SubmissionSignal {
    fn park(&self) -> bool {
        !matches!(
            self.state
                .compare_exchange(RUNNING, WAITING, Ordering::AcqRel, Ordering::Acquire),
            Err(COMPLETE)
        )
    }

    fn finish(&self) -> bool {
        self.state.swap(COMPLETE, Ordering::AcqRel) == WAITING
    }
}

// Also wake the event loop if the worker drops the job without a reply.
struct Reply {
    send: Option<mpsc::SyncSender<Result<Timing, String>>>,
    signal: Arc<SubmissionSignal>,
}
impl Reply {
    fn complete(mut self, result: Result<Timing, String>) {
        if let Some(send) = self.send.take() {
            let _ = send.send(result);
        }
    }
}
impl Drop for Reply {
    fn drop(&mut self) {
        drop(self.send.take());
        if self.signal.finish()
            && let Some(events) = self.signal.wake.get()
        {
            events.post(UserEvent::WindowSubmitted(self.signal.clone()));
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Timing {
    pub frame: u64,
    pub work: xrack_renderer_wgpu::CanvasWork,
    pub pipelines: xrack_renderer_wgpu::PipelineActivity,
    pub handed_off: Instant,
    pub render_start: Instant,
    pub submitted: Instant,
    pub presented: Instant,
    pub next_prepare: Option<(Instant, Instant)>,
    pub deferred_redraws: u64,
    pub first_deferred: Option<Instant>,
}

impl Timing {
    pub fn profile(&self) -> WorkerProfile {
        let elapsed = |a: Instant, b: Instant| {
            xrack_runtime::frame_profile::micros(b.saturating_duration_since(a))
        };
        WorkerProfile {
            queue_us: elapsed(self.handed_off, self.render_start),
            encode_submit_us: elapsed(self.render_start, self.submitted),
            present_call_us: elapsed(self.submitted, self.presented),
            overlap_us: xrack_runtime::frame_profile::micros(self.overlap()),
            deferred_redraws: self.deferred_redraws,
            pressure_us: self
                .first_deferred
                .map_or(0, |t| elapsed(t, self.presented)),
        }
    }

    pub fn overlap(&self) -> std::time::Duration {
        self.next_prepare
            .map_or(std::time::Duration::ZERO, |(start, end)| {
                end.min(self.submitted)
                    .saturating_duration_since(start.max(self.render_start))
            })
    }
}

struct Pending {
    signal: Arc<SubmissionSignal>,
    deferred_redraws: u64,
    first_deferred: Option<Instant>,
    observer: Option<Box<dyn FnOnce(WorkerProfile)>>,
    done: Receiver<Result<Timing, String>>,
    next_prepare: Option<(Instant, Instant)>,
}

#[derive(Default)]
pub(crate) struct WindowPipeline {
    #[cfg(target_os = "windows")]
    pub missed_step: bool,
    pending: Option<Pending>,
}

impl WindowPipeline {
    /// Defers only the timer's own request. Input, OS damage and a pending
    /// viewport wake must still be able to draw before the next fixed step.
    #[cfg(target_os = "windows")]
    pub fn defer_fixed_redraw(
        &self,
        timers: &xrack_runtime::TimerQueue,
        wake: &mut Option<Instant>,
        now: Instant,
    ) -> bool {
        if !self.missed_step {
            return false;
        }
        let Some(at) = timers
            .next_game_step()
            .and_then(|delta| now.checked_add(delta))
        else {
            return false;
        };
        // A mixed queue contains a display-driven animation that needs
        // the normal redraw path even if a fixed clock is also pending.
        if !timers.fixed_step_due(at) {
            return false;
        }
        *wake = Some(wake.map_or(at, |old| old.min(at)));
        true
    }

    /// Called before input sampling, animation ticks or surface acquisition.
    /// Coalesce redraws while busy. The event loop keeps servicing input.
    pub fn defer(&mut self, events: &WindowEvents) -> bool {
        let Some(p) = &mut self.pending else {
            return false;
        };
        if p.signal.state.load(Ordering::Acquire) == COMPLETE {
            return false;
        }
        p.signal.wake.get_or_init(|| events.clone());
        if !p.signal.park() {
            return false;
        }
        p.first_deferred.get_or_insert_with(Instant::now);
        p.deferred_redraws = p.deferred_redraws.saturating_add(1);
        true
    }

    pub fn matches(&self, signal: &Arc<SubmissionSignal>) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(signal, &p.signal))
    }

    pub fn observe(
        &mut self,
        events: Option<&WindowEvents>,
        observer: impl FnOnce(WorkerProfile) + 'static,
    ) {
        if let Some(p) = &mut self.pending {
            p.observer = Some(Box::new(observer));
            // A static UI may have no subsequent redraw. Publish the final
            // sample without scheduling a synthetic frame. If the worker
            // won the race, the UI thread is responsible for the wake.
            if let Some(events) = events {
                p.signal.wake.get_or_init(|| events.clone());
                if !p.signal.park() {
                    events.post(UserEvent::WindowSubmitted(p.signal.clone()));
                }
            }
        }
    }

    pub fn dispatch(
        &mut self,
        renderer: &mut Renderer,
        frame: u64,
        present: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        self.dispatch_with_tail(renderer, frame, || ([None, None], ()), move |()| present());
    }

    pub fn dispatch_with_tail<T: 'static>(
        &mut self,
        renderer: &mut Renderer,
        frame: u64,
        prepare: impl FnOnce() -> ([Option<wgpu::CommandBuffer>; 2], T) + Send + 'static,
        present: impl FnOnce(T) -> Result<(), String> + Send + 'static,
    ) {
        debug_assert!(self.pending.is_none());
        let (send, done) = mpsc::sync_channel(1);
        let signal = Arc::<SubmissionSignal>::default();
        let reply = Reply {
            send: Some(send),
            signal: signal.clone(),
        };
        #[cfg(target_os = "macos")]
        let prepare = {
            let producer = std::thread::current().id();
            move || {
                // enqueue_window can run inline when threading is disabled.
                if std::thread::current().id() != producer {
                    crate::metal_presentation::configure_display_worker();
                }
                prepare()
            }
        };
        let handed_off = Instant::now();
        renderer.dispatch_window_with_tail(
            prepare,
            move |render_start, submitted, work, pipelines, token| {
                #[cfg(target_os = "macos")]
                let result = objc2::rc::autoreleasepool(|_| present(token));
                #[cfg(not(target_os = "macos"))]
                let result = present(token);
                reply.complete(result.map(|()| Timing {
                    first_deferred: None,
                    deferred_redraws: 0,
                    frame,
                    handed_off,
                    work,
                    pipelines,
                    render_start,
                    submitted,
                    presented: Instant::now(),
                    next_prepare: None,
                }));
            },
        );
        self.pending = Some(Pending {
            signal,
            first_deferred: None,
            deferred_redraws: 0,
            observer: None,
            done,
            next_prepare: None,
        });
    }

    pub fn prepared(&mut self, start: Instant, end: Instant) {
        if let Some(pending) = &mut self.pending {
            pending.next_prepare = Some((start, end));
        }
    }

    /// Presentation was scheduled, not necessarily displayed. The surface
    /// cannot be resized or acquired again before this point.
    pub fn drain(&mut self) -> Result<Option<Timing>, String> {
        let Some(pending) = self.pending.take() else {
            return Ok(None);
        };
        let mut timing = pending
            .done
            .recv()
            .map_err(|_| "window render thread disconnected")??;
        timing.next_prepare = pending.next_prepare;
        timing.first_deferred = pending.first_deferred;
        timing.deferred_redraws = pending.deferred_redraws;
        if let Some(observe) = pending.observer {
            observe(timing.profile());
        }
        Ok(Some(timing))
    }
}

impl Drop for WindowPipeline {
    fn drop(&mut self) {
        if let Err(error) = self.drain() {
            eprintln!("XRack window render did not complete. {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[cfg(target_os = "windows")]
    #[test]
    fn missed_step_waits_only_for_fixed_clocks_and_preserves_an_earlier_wake() {
        use xrack_runtime::{TimerConfig, TimerQueue, TimerSlot};
        let start = Instant::now();
        let clock = TimerSlot::frame().register(TimerConfig::fixed_step(100, 4), |_| true);
        let second = TimerSlot::frame().register(TimerConfig::fixed_step(50, 4), |_| true);
        let frame = TimerSlot::frame().register(TimerConfig::frame(), |_| true);
        let mut timers = TimerQueue::default();
        timers.sync(start, [&clock, &second]);
        timers.set_frame_baselines(start);
        let now = start + Duration::from_millis(6);
        assert!(timers.frame_deliveries(now).is_empty());
        let mut pipeline = WindowPipeline::default();
        let mut wake = None;
        assert!(!pipeline.defer_fixed_redraw(&timers, &mut wake, now));
        pipeline.missed_step = true;
        assert!(pipeline.defer_fixed_redraw(&timers, &mut wake, now));
        assert_eq!(wake, Some(start + Duration::from_millis(10)));
        let earlier = now + Duration::from_millis(1);
        wake = Some(earlier);
        assert!(pipeline.defer_fixed_redraw(&timers, &mut wake, now));
        assert_eq!(wake, Some(earlier));
        timers.sync(now, [&clock, &frame]);
        wake = None;
        assert!(!pipeline.defer_fixed_redraw(&timers, &mut wake, now));
        assert_eq!(wake, None);
        timers.sync(now, []);
        assert!(!pipeline.defer_fixed_redraw(&timers, &mut wake, now));
    }

    #[test]
    fn bursts_arm_one_wake_and_a_finished_frame_never_parks() {
        let gate = SubmissionSignal::default();
        for _ in 0..1000 {
            assert!(gate.park());
        }
        assert!(gate.finish());
        assert!(!gate.finish());
        assert!(!gate.park());
        let ready = SubmissionSignal::default();
        assert!(!ready.finish());
        assert!(!ready.park());
    }

    #[test]
    fn disconnect_unparks_waiter_and_rejects_a_late_signal() {
        let signal = Arc::<SubmissionSignal>::default();
        let (send, done) = mpsc::sync_channel(1);
        let mut pipeline = WindowPipeline {
            #[cfg(target_os = "windows")]
            missed_step: false,
            pending: Some(Pending {
                signal: signal.clone(),
                done,
                first_deferred: None,
                deferred_redraws: 0,
                observer: None,
                next_prepare: None,
            }),
        };
        assert!(pipeline.matches(&signal));
        assert!(!pipeline.matches(&Arc::default()));
        assert!(signal.park());
        drop(Reply {
            send: Some(send),
            signal: signal.clone(),
        });
        assert!(!signal.park());
        assert!(pipeline.drain().is_err());
        assert!(!pipeline.matches(&signal));
    }

    #[test]
    fn only_actual_worker_and_gui_work_overlap() {
        let t = Instant::now();
        let at = |n| t + Duration::from_micros(n);
        let mut timing = Timing {
            first_deferred: Some(at(30)),
            deferred_redraws: 3,
            frame: 1,
            work: Default::default(),
            pipelines: Default::default(),
            handed_off: t,
            render_start: at(8),
            submitted: at(50),
            presented: at(95),
            next_prepare: Some((at(3), at(25))),
        };
        assert_eq!(timing.profile().pressure_us, 65);
        assert_eq!(timing.profile().deferred_redraws, 3);
        assert_eq!(timing.overlap(), Duration::from_micros(17));
        timing.next_prepare = Some((at(60), at(80)));
        assert_eq!(timing.overlap(), Duration::ZERO);
    }
}
