//! Native game windows keep at most one or two frames outstanding.
//! While waiting for a slot the event loop continues handling input and
//! layout invalidations. Sample animation only once a frame can be drawn.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct GameWindowOptions {
    /// 1 minimizes queueing. 2 lets the CPU prepare a frame while the GPU draws.
    pub max_frames_in_flight: u8,
    /// Zero runs at display cadence. The simulation clock remains independent.
    pub frame_rate_limit: u16,
}

impl Default for GameWindowOptions {
    fn default() -> Self {
        Self {
            max_frames_in_flight: 2,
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
}
impl Pacer {
    pub(crate) fn new(options: GameWindowOptions) -> Self {
        Self {
            period: (options.frame_rate_limit != 0)
                .then(|| Duration::from_nanos(1_000_000_000 / u64::from(options.frame_rate_limit))),
            next: None,
            #[cfg(target_os = "macos")]
            gate: Gate::new(options.max_frames_in_flight),
        }
    }
    pub(crate) fn sampled(&mut self, now: Instant) {
        let Some(period) = self.period else { return };
        // Do not accumulate scheduling error or replay missed deadlines.
        self.next = Some(
            self.next
                .filter(|&t| t <= now && now - t < period)
                .unwrap_or(now)
                + period,
        );
    }
    pub(crate) fn deadline(&self, now: Instant) -> Option<Instant> {
        self.next.filter(|t| *t > now)
    }
}

#[cfg(any(target_os = "macos", test))]
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct Flight {
    pending: AtomicUsize,
    waiting: AtomicBool,
}
#[cfg(any(target_os = "macos", test))]
pub(crate) struct Gate {
    live: Arc<Flight>,
    limit: usize,
    blocked_since: Option<Instant>,
}
#[cfg(any(target_os = "macos", test))]
impl Gate {
    fn new(n: u8) -> Self {
        Self {
            live: Arc::default(),
            limit: usize::from(n),
            blocked_since: None,
        }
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
                self.live = Arc::default();
            }
        }
        self.live.waiting.store(false, Ordering::SeqCst);
        self.blocked_since = None;
        None
    }
    pub(crate) fn submit(&self) -> Ticket {
        self.live.pending.fetch_add(1, Ordering::SeqCst);
        Ticket {
            live: self.live.clone(),
            completed: AtomicBool::new(false),
        }
    }
}
#[cfg(any(target_os = "macos", test))]
pub(crate) struct Ticket {
    live: Arc<Flight>,
    completed: AtomicBool,
}
#[cfg(any(target_os = "macos", test))]
impl Ticket {
    pub(crate) fn complete(&self) -> bool {
        if self.completed.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.live.pending.fetch_sub(1, Ordering::SeqCst);
        self.live.waiting.swap(false, Ordering::SeqCst)
    }
}
#[cfg(any(target_os = "macos", test))]
impl Drop for Ticket {
    fn drop(&mut self) {
        self.complete();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
