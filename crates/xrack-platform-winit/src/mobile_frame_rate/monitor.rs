//! Submission cadence on a live surface. GPU completion and physical display
//! refresh are different clocks and are intentionally not inferred here.
use std::time::Instant;

/// A bounded foreground interval, reported after at least 2 seconds and 30
/// submitted frames. The first submission sets the epoch.
#[derive(Debug, Clone, Copy)]
pub struct SubmissionPacing {
    pub intervals: usize,
    pub duration_us: u64,
    pub p50_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    /// Highest common rate supported by p95 with 5% scheduling tolerance.
    /// None indicates pacing below 24 Hz or an intermittently updated scene.
    pub sustained_hz: Option<u16>,
}
impl SubmissionPacing {
    pub fn submissions_per_second(self) -> f64 {
        1_000_000. * self.intervals as f64 / self.duration_us.max(1) as f64
    }
}

pub(crate) struct Monitor {
    last: Option<(Instant, [u32; 2])>,
    gaps: Vec<u64>,
    total: u64,
    report: Box<dyn FnMut(SubmissionPacing) + Send>,
}
impl Monitor {
    pub(crate) fn new(report: impl FnMut(SubmissionPacing) + Send + 'static) -> Self {
        Self {
            last: None,
            gaps: Vec::with_capacity(256),
            total: 0,
            report: Box::new(report),
        }
    }
    pub(crate) fn reset(&mut self) {
        self.gaps.clear();
        self.total = 0;
        self.last = None;
    }
    pub(crate) fn submitted(&mut self, now: Instant, size: [u32; 2]) {
        if self.last.is_some_and(|(_, prev)| prev != size) {
            self.reset();
        }
        let Some((previous, _)) = self.last.replace((now, size)) else {
            return;
        };
        let us = now
            .saturating_duration_since(previous)
            .as_micros()
            .min(u64::MAX as u128) as u64;
        self.gaps.push(us);
        self.total = self.total.saturating_add(us);
        if self.gaps.len() < 256 && (self.total < 2_000_000 || self.gaps.len() < 30) {
            return;
        }
        self.gaps.sort_unstable();
        let percentile = |n: usize| self.gaps[(self.gaps.len() * n).div_ceil(100) - 1];
        let p95 = percentile(95);
        let sustained_hz = [120u16, 90, 60, 45, 30, 24]
            .into_iter()
            .find(|hz| p95.saturating_mul(u64::from(*hz)) <= 1_050_000);
        (self.report)(SubmissionPacing {
            intervals: self.gaps.len(),
            duration_us: self.total,
            p50_us: percentile(50),
            p95_us: p95,
            p99_us: percentile(99),
            sustained_hz,
        });
        self.gaps.clear();
        self.total = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc::channel, time::Duration};
    #[test]
    fn samples_real_intervals_and_resets_on_rotation_or_background() {
        let (tx, rx) = channel();
        let mut monitor = Monitor::new(move |stats| tx.send(stats).unwrap());
        let mut at = Instant::now();
        for (count, us, size) in [(90, 16667, [390, 844]), (60, 16667, [844, 390])] {
            for _ in 0..count {
                at += Duration::from_micros(us);
                monitor.submitted(at, size);
            }
        }
        assert!(rx.try_recv().is_err());
        monitor.reset();
        at += Duration::from_secs(3600);
        for _ in 0..=120 {
            at += Duration::from_micros(16667);
            monitor.submitted(at, [844, 390]);
        }
        let high = rx.try_recv().unwrap();
        assert_eq!(high.sustained_hz, Some(60));
        assert_eq!(high.intervals, 120);
        assert_eq!(high.duration_us, 120 * 16667);
        assert_eq!(high.p50_us, 16667);
        assert!((high.submissions_per_second() - 60.).abs() < 0.01);
        for i in 0..60 {
            at += Duration::from_micros(if i == 15 { 100000 } else { 33334 });
            monitor.submitted(at, [844, 390]);
        }
        let slow = rx.try_recv().unwrap();
        assert_eq!(slow.sustained_hz, Some(30));
        assert_eq!(slow.p95_us, 33334);
        assert_eq!(slow.p99_us, 100000);
    }
}
