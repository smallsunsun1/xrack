//! Bounded UI frame measurements shared by native windows and offscreen runs.
use crate::{ui_trace, update_profile::UpdateSample};
use std::{
    collections::VecDeque,
    io::{self, Write},
    time::Duration,
};

const HISTORY: usize = 240;
const BEFORE: usize = 30;
const AFTER: usize = 15;

pub fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Preparation {
    pub micros: u64,
    pub evaluations: usize,
    pub cache_hits: usize,
    pub layouts: usize,
    pub layout_reuses: usize,
    pub rows: usize,
}

impl From<&UpdateSample> for Preparation {
    fn from(sample: &UpdateSample) -> Self {
        Self {
            micros: sample.cpu_micros,
            evaluations: sample.property_evaluations,
            cache_hits: sample.property_cache_hits,
            layouts: sample.layout_runs,
            layout_reuses: sample.layout_reuses,
            rows: sample.materialized_rows,
        }
    }
}

impl Preparation {
    pub fn add(&mut self, other: Self) {
        self.micros = self.micros.saturating_add(other.micros);
        self.evaluations = self.evaluations.saturating_add(other.evaluations);
        self.cache_hits = self.cache_hits.saturating_add(other.cache_hits);
        self.layouts = self.layouts.saturating_add(other.layouts);
        self.layout_reuses = self.layout_reuses.saturating_add(other.layout_reuses);
        self.rows = self.rows.saturating_add(other.rows);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub number: u64,
    pub at_us: u64,
    pub revision: u64,
    pub preparation: Preparation,
    pub acquire_us: u64,
    pub draw_us: u64,
    pub gpu_wait_us: Option<u64>,
    pub input_to_submit_us: Option<u64>,
    pub submissions: usize,
}

impl Frame {
    pub fn work_us(self) -> u64 {
        self.preparation
            .micros
            .saturating_add(self.acquire_us)
            .saturating_add(self.draw_us)
            .saturating_add(self.gpu_wait_us.unwrap_or(0))
    }

    fn write_csv(self, out: &mut impl Write, budget_us: u64, incident: bool) -> io::Result<()> {
        let preparation = self.preparation;
        write!(
            out,
            "{},{},{},{},{},{},{},{},",
            self.number,
            self.at_us,
            self.revision,
            budget_us,
            u8::from(incident),
            preparation.micros,
            self.acquire_us,
            self.draw_us
        )?;
        if let Some(wait) = self.gpu_wait_us {
            write!(out, "{wait}")?;
        }
        write!(out, ",")?;
        if let Some(latency) = self.input_to_submit_us {
            write!(out, "{latency}")?;
        }
        writeln!(
            out,
            ",{},{},{},{},{},{},{}",
            preparation.evaluations,
            preparation.cache_hits,
            preparation.layouts,
            preparation.layout_reuses,
            preparation.rows,
            self.submissions,
            self.work_us()
        )
    }
}

/// Retains recent frames and the neighborhood of the highest-work frame over budget.
pub struct Capture {
    budget_us: u64,
    frames_seen: u64,
    recent: VecDeque<Frame>,
    slow: Option<SlowFrame>,
}

struct SlowFrame {
    peak: Frame,
    context: Vec<Frame>,
    remaining: usize,
}

impl Capture {
    pub fn new(budget_us: u64) -> Self {
        Self {
            budget_us,
            frames_seen: 0,
            recent: VecDeque::new(),
            slow: None,
        }
    }

    pub fn next_number(&self) -> u64 {
        self.frames_seen + 1
    }

    pub fn record(&mut self, mut frame: Frame) -> Frame {
        frame.number = self.next_number();
        self.frames_seen = frame.number;
        let work_us = frame.work_us();
        if work_us > self.budget_us
            && self
                .slow
                .as_ref()
                .is_none_or(|slow| work_us > slow.peak.work_us())
        {
            let mut context = Vec::with_capacity(BEFORE + 1 + AFTER);
            context.extend(
                self.recent
                    .iter()
                    .skip(self.recent.len().saturating_sub(BEFORE)),
            );
            context.push(frame);
            self.slow = Some(SlowFrame {
                peak: frame,
                context,
                remaining: AFTER,
            });
        } else if let Some(slow) = &mut self.slow
            && slow.remaining > 0
        {
            slow.context.push(frame);
            slow.remaining -= 1;
        }
        if self.recent.len() == HISTORY {
            self.recent.pop_front();
        }
        self.recent.push_back(frame);
        frame
    }

    /// Report each frame once, including incident context that fell out of recent history.
    pub fn write_csv(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(
            out,
            "frame,at_us,revision,budget_us,slow_context,prepare_us,acquire_us,draw_us,gpu_wait_us,input_to_submit_us,evaluations,cache_hits,layouts,layout_reuses,rows,submissions,work_us"
        )?;
        let slow = self
            .slow
            .as_ref()
            .map_or(&[][..], |slow| slow.context.as_slice());
        let first_recent = self.recent.front().map_or(0, |frame| frame.number);
        for frame in slow.iter().take_while(|frame| frame.number < first_recent) {
            frame.write_csv(&mut out, self.budget_us, true)?;
        }
        let context = slow.first().zip(slow.last());
        for frame in &self.recent {
            let in_context = context
                .is_some_and(|(first, last)| (first.number..=last.number).contains(&frame.number));
            frame.write_csv(&mut out, self.budget_us, in_context)?;
        }
        Ok(())
    }
}

pub fn measure_preparation(
    window_id: u64,
    frame: u64,
    update: impl FnOnce(),
) -> Option<Preparation> {
    measure_update(window_id, frame, update)
        .as_ref()
        .map(Preparation::from)
}

#[doc(hidden)]
pub fn measure_update(window_id: u64, frame: u64, update: impl FnOnce()) -> Option<UpdateSample> {
    let span = tracing::debug_span!(target: ui_trace::TARGET, "window_update", window_id, frame);
    span.in_scope(|| crate::update_profile::measure(update))
}

pub fn submitted(window_id: u64, frame: Frame) {
    tracing::debug!(
        target: ui_trace::TARGET,
        event = "profile_frame_submitted",
        window_id,
        frame = frame.number,
        prepared_revision = frame.revision,
        measured_work_us = frame.work_us(),
        input_to_submit_us = frame.input_to_submit_us,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_worst_frame_with_neighbors_after_history_wraps()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut capture = Capture::new(100);
        for i in 1..=HISTORY + 100 {
            let draw_us = match i {
                36 => 150,
                40 => 225,
                _ => 99,
            };
            capture.record(Frame {
                draw_us,
                ..Frame::default()
            });
        }

        let mut csv = Vec::new();
        capture.write_csv(&mut csv)?;
        let csv = String::from_utf8(csv)?;
        let rows: Vec<_> = csv.lines().skip(1).collect();
        assert_eq!(rows.len(), BEFORE + 1 + AFTER + HISTORY);
        assert!(rows[0].starts_with("10,0,0,100,1,"));
        assert!(rows[30].starts_with("40,0,0,100,1,0,0,225,,,"));
        assert!(rows[45].starts_with("55,0,0,100,1,"));
        assert!(rows[46].starts_with("101,0,0,100,0,"));
        Ok(())
    }

    #[test]
    fn export_keeps_optional_timings_and_deduplicates_incident()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut capture = Capture::new(100);
        capture.record(Frame {
            draw_us: 70,
            gpu_wait_us: Some(60),
            ..Frame::default()
        });
        capture.record(Frame {
            input_to_submit_us: Some(1000),
            ..Frame::default()
        });
        let mut csv = Vec::new();
        capture.write_csv(&mut csv)?;
        let csv = String::from_utf8(csv)?;
        let rows: Vec<_> = csv.lines().skip(1).collect();
        assert_eq!(
            rows,
            [
                "1,0,0,100,1,0,0,70,60,,0,0,0,0,0,0,130",
                "2,0,0,100,1,0,0,0,,1000,0,0,0,0,0,0,0"
            ]
        );
        Ok(())
    }
}
