use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use web_time::Instant;

const WINDOW: Duration = Duration::from_secs(1);
const WINDOW_MICROS: u64 = 1_000_000;
const MAX_STAMPS: usize = 512;

/// Frame cadence measured in one clock domain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameCadenceSample {
    pub frame: u64,
    pub frames_per_second: u64,
    pub interval_micros: Option<u64>,
    pub max_interval_micros: Option<u64>,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowFrameTiming {
    pub submitted: FrameCadenceSample,
    pub presented: Option<FrameCadenceSample>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Stamp {
    micros: u64,
    frame: u64,
}

/// Bounded history shared by submission and presentation sampling.
#[doc(hidden)]
#[derive(Default)]
pub struct FrameCadence {
    stamps: VecDeque<Stamp>,
    dropped: Option<u64>,
}

impl FrameCadence {
    pub fn record(&mut self, frame: u64, micros: u64) {
        let stamp = Stamp { micros, frame };
        if self.stamps.back().is_some_and(|latest| stamp <= *latest) {
            // Drawable callbacks may arrive out of order.
            let index = self.stamps.partition_point(|old| *old < stamp);
            if self.stamps.get(index) == Some(&stamp) {
                return;
            }
            self.stamps.insert(index, stamp);
        } else {
            self.stamps.push_back(stamp);
        }

        if let Some(cutoff) = self
            .stamps
            .back()
            .and_then(|last| last.micros.checked_sub(WINDOW_MICROS))
        {
            // Keep the predecessor of the first frame in the window.
            while self.stamps.get(1).is_some_and(|next| next.micros <= cutoff) {
                self.stamps.pop_front();
            }
            if self.dropped.is_some_and(|time| time <= cutoff) {
                self.dropped = None;
            }
        }
        if self.stamps.len() > MAX_STAMPS {
            self.dropped = self
                .dropped
                .max(self.stamps.pop_front().map(|entry| entry.micros));
        }
    }

    pub fn sample(&self, now_micros: u64) -> Option<FrameCadenceSample> {
        let latest = self.stamps.back()?;
        let cutoff = now_micros.max(latest.micros).checked_sub(WINDOW_MICROS);
        let active = |time| cutoff.is_none_or(|cutoff| time > cutoff);
        if !active(latest.micros) {
            return None;
        }
        let previous = self.stamps.iter().rev().nth(1);
        let first = self.stamps.partition_point(|entry| !active(entry.micros));
        let max_interval_micros = self
            .stamps
            .iter()
            .zip(self.stamps.iter().skip(1))
            .skip(first.saturating_sub(1))
            .map(|(before, after)| after.micros - before.micros)
            .max();
        Some(FrameCadenceSample {
            frame: latest.frame,
            frames_per_second: (self.stamps.len() - first) as u64,
            interval_micros: previous.map(|before| latest.micros - before.micros),
            max_interval_micros,
            truncated: self.dropped.is_some_and(active),
        })
    }
}

#[derive(Default)]
struct PresentedCadence {
    history: FrameCadence,
    newest_receipt: Option<(Stamp, Instant)>,
}

/// Shared by the renderer and an asynchronous drawable callback.
#[doc(hidden)]
#[derive(Default)]
pub struct PresentationTiming(Arc<Mutex<PresentedCadence>>);

impl PresentationTiming {
    pub fn feedback(&self, frame: u64) -> PresentationCadenceFeedback {
        PresentationCadenceFeedback {
            frame,
            timing: Arc::clone(&self.0),
        }
    }

    pub fn sample(&self, now: Instant) -> Option<FrameCadenceSample> {
        let cadence = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (latest, received_at) = cadence.newest_receipt?;
        let age = now.saturating_duration_since(received_at);
        if age >= WINDOW {
            return None;
        }
        cadence
            .history
            .sample(latest.micros.saturating_add(age.as_micros() as u64))
    }
}

#[doc(hidden)]
pub struct PresentationCadenceFeedback {
    frame: u64,
    timing: Arc<Mutex<PresentedCadence>>,
}

impl PresentationCadenceFeedback {
    pub fn record(&self, host_micros: u64) {
        let stamp = Stamp {
            micros: host_micros,
            frame: self.frame,
        };
        let mut cadence = self.timing.lock().unwrap_or_else(PoisonError::into_inner);
        if cadence
            .newest_receipt
            .is_none_or(|(newest, _)| stamp > newest)
        {
            cadence.newest_receipt = Some((stamp, Instant::now()));
        }
        cadence.history.record(stamp.frame, stamp.micros);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadence_keeps_the_interval_crossing_the_window_boundary() {
        let mut frames = FrameCadence::default();
        for (frame, time) in [(1, 0), (2, 10_000), (3, 45_000), (4, 1_010_000)] {
            frames.record(frame, time);
        }
        let sample = frames.sample(1_010_000).unwrap();
        assert_eq!(sample.frames_per_second, 2);
        assert_eq!(sample.interval_micros, Some(965_000));
        assert_eq!(sample.max_interval_micros, Some(965_000));
        assert!(frames.sample(2_010_000).is_none());
    }

    #[test]
    fn overflow_is_reported_only_while_samples_are_missing() {
        let mut frames = FrameCadence::default();
        for frame in 1..=600 {
            frames.record(frame, frame * 1000);
        }
        let sample = frames.sample(600_000).unwrap();
        assert_eq!(sample.frames_per_second, MAX_STAMPS as u64);
        assert!(sample.truncated);
        frames.record(601, 1_601_000);
        assert!(!frames.sample(1_601_000).unwrap().truncated);
    }

    #[test]
    fn presented_frames_use_host_order_and_expire_after_idle() {
        let timing = PresentationTiming::default();
        timing.feedback(3).record(12_040);
        timing.feedback(1).record(12_000);
        timing.feedback(2).record(12_017);
        timing.feedback(2).record(12_017);
        let now = Instant::now();
        let sample = timing.sample(now).unwrap();
        assert_eq!(sample.frame, 3);
        assert_eq!(sample.frames_per_second, 3);
        assert_eq!(sample.interval_micros, Some(23));
        assert_eq!(sample.max_interval_micros, Some(23));
        assert!(timing.sample(now + WINDOW).is_none());
    }
}
