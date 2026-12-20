//! Schedule a display refresh no sooner than the configured animation interval.

pub(crate) mod monitor;

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct MobileFrameRate {
    interval: Duration,
    sampled: Cell<Option<Instant>>,
    deferred: Cell<Option<Instant>>,
}

impl MobileFrameRate {
    /// Update the rate. Returns whether a previous deadline needs to be rescheduled.
    pub(crate) fn set(&mut self, frames_per_second: u16) -> bool {
        let interval = if frames_per_second == 0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(1.0 / f64::from(frames_per_second))
        };
        if self.interval == interval {
            return false;
        }
        self.interval = interval;
        self.deferred.take().is_some()
    }

    pub(crate) fn defer(&self, now: Instant) -> bool {
        let deadline = self
            .sampled
            .get()
            .and_then(|sampled| sampled.checked_add(self.interval))
            .filter(|deadline| *deadline > now);
        self.deferred.set(deadline);
        deadline.is_some()
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.deferred.get()
    }

    pub(crate) fn take_due(&self, now: Instant) -> bool {
        if self.deadline().is_some_and(|deadline| deadline <= now) {
            self.deferred.take();
            return true;
        }
        false
    }

    pub(crate) fn sampled(&self, now: Instant) {
        if !self.interval.is_zero() {
            self.sampled.set(Some(now));
            self.deferred.take();
        }
    }

    pub(crate) fn pause(&self) {
        self.sampled.take();
        self.deferred.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_follow_sampled_time_under_an_animation_limit() {
        let start = Instant::now();
        let mut rate = MobileFrameRate::default();
        assert!(!rate.defer(start));
        rate.set(20);
        rate.sampled(start);
        assert!(rate.defer(start + Duration::from_millis(5)));
        assert_eq!(rate.deadline(), Some(start + Duration::from_millis(50)));
        assert!(!rate.take_due(start + Duration::from_millis(49)));
        assert!(rate.take_due(start + Duration::from_millis(50)));
        assert_eq!(rate.deadline(), None);
        assert!(!rate.take_due(start + Duration::from_millis(75)));
    }

    #[test]
    fn pending_requests_can_be_rescheduled_on_policy_or_lifecycle_change() {
        let start = Instant::now();
        let mut rate = MobileFrameRate::default();
        rate.set(10);
        rate.sampled(start);
        assert!(rate.defer(start));
        assert!(rate.set(25));
        assert!(rate.defer(start));
        assert_eq!(rate.deadline(), Some(start + Duration::from_millis(40)));
        assert!(rate.set(0));
        assert!(!rate.defer(start));

        rate.set(25);
        rate.sampled(start);
        assert!(rate.defer(start));
        rate.pause();
        assert!(!rate.defer(start));
        assert_eq!(rate.deadline(), None);
    }
}
