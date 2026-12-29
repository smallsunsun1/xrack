//! Sparse, nonblocking viewport pass samples with caller-supplied frame IDs.
use std::{
    cell::RefCell,
    collections::VecDeque,
    io::Write,
    rc::{Rc, Weak},
};
use xrack_runtime::ViewportGpuFrame;

const HISTORY: usize = 4096;
// Relative time avoids precision loss when converting large GPU ticks.
// Adjacent or nested passes can overlap on a tile-based GPU.
pub(super) struct Interval {
    view: usize,
    name: String,
    // Keep the integer origin. Converting large absolute timestamps to
    // floating point before subtracting loses short cross-frame intervals.
    origin_ticks: u64,
    tick_ns: f32,
    start: u64,
    end: u64,
}
pub(super) fn timeline(entries: &[(usize, String)], bytes: &[u8], period: f32) -> Vec<Interval> {
    if !period.is_finite() || period <= 0. || bytes.len() != entries.len() * 16 {
        return Vec::new();
    }
    let ticks = bytes.as_chunks::<16>().0;
    fn read(pair: &[u8; 16]) -> &[[u8; 8]] {
        pair.as_chunks::<8>().0
    }
    let base = ticks
        .iter()
        .map(|pair| u64::from_ne_bytes(read(pair)[0]))
        .filter(|t| *t > 0)
        .min()
        .unwrap_or(0);
    let ns = |t: u64| ((t - base) as f64 * f64::from(period)).round() as u64;
    entries
        .iter()
        .zip(ticks)
        .map(|((view, name), tick)| {
            let times = read(tick);
            let (a, b) = (u64::from_ne_bytes(times[0]), u64::from_ne_bytes(times[1]));
            let (start, end) = if a == 0 || b < a {
                (1, 0)
            } else {
                (ns(a), ns(b))
            };
            Interval {
                view: *view,
                name: name.clone(),
                origin_ticks: base,
                tick_ns: period,
                start,
                end,
            }
        })
        .collect()
}
pub(super) fn scene_span(rows: &[Interval]) -> Option<u64> {
    let mut first = u64::MAX;
    let mut last = 0;
    for r in rows.iter().filter(|r| r.view != super::UI) {
        if r.start > r.end {
            return None;
        }
        first = first.min(r.start);
        last = last.max(r.end);
    }
    last.checked_sub(first)
        .filter(|ns| (1..=1_000_000_000).contains(ns))
}
fn ui_times(rows: &[Interval]) -> Option<(usize, u64, u64)> {
    let mut ranges: Vec<_> = rows
        .iter()
        .filter(|r| r.view == super::UI)
        .map(|r| (r.start, r.end))
        .collect();
    ranges.sort_unstable();
    let first = ranges.first()?.0;
    let mut end = first;
    let mut busy = 0;
    for &(a, b) in &ranges {
        if b < a {
            return None;
        }
        busy += b.saturating_sub(a.max(end));
        end = end.max(b);
    }
    (busy > 0).then_some((ranges.len(), busy, end - first))
}

struct Sample {
    timeline: Vec<Interval>,
    id: u64,
    span_ns: Option<u64>,
    gpu: ViewportGpuFrame,
}
type History = RefCell<VecDeque<Sample>>;
pub(super) struct Request {
    frame: u64,
    history: Weak<History>,
}
impl Request {
    pub(super) fn publish(
        self,
        frame: &ViewportGpuFrame,
        span_ns: Option<u64>,
        timeline: Vec<Interval>,
    ) {
        if let Some(history) = self.history.upgrade() {
            let mut data = history.borrow_mut();
            if data.len() == HISTORY {
                data.pop_front();
            }
            data.push_back(Sample {
                id: self.frame,
                timeline,
                span_ns: span_ns.filter(|_| !frame.truncated),
                gpu: frame.clone(),
            });
        }
    }
}

/// Collect asynchronous timestamp results without enabling draw-command inspection.
/// Query pressure can drop samples. No missing sample is interpreted as a zero.
#[derive(Default)]
pub struct GpuPassCapture {
    history: Rc<History>,
}
impl GpuPassCapture {
    pub(crate) fn intervals(&self, id: u64) -> Vec<(String, String, u64, u64)> {
        let history = self.history.borrow();
        let Some(sample) = history.iter().rev().find(|s| s.id == id) else {
            return Vec::new();
        };
        if sample.gpu.truncated || sample.timeline.iter().any(|r| r.end < r.start) {
            return Vec::new();
        }
        sample
            .timeline
            .iter()
            .map(|r| {
                (
                    if r.view == super::UI {
                        "UI".to_owned()
                    } else {
                        format!("View {}", r.view)
                    },
                    r.name.clone(),
                    r.start,
                    r.end,
                )
            })
            .collect()
    }

    /// Call before drawing each frame, including frames between samples. A zero
    /// interval, missing device feature or frame zero disables the request.
    pub fn sample(&self, renderer: &mut crate::Renderer, frame: u64, every: u64) {
        let due = frame != 0
            && every != 0
            && (frame - 1).is_multiple_of(every)
            && renderer
                .device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY);
        renderer.viewport_gpu_timing.capture = due.then(|| Request {
            frame,
            history: Rc::downgrade(&self.history),
        });
    }

    /// One row per complete UI sample. Merge overlapping GPU intervals and
    /// keep queue gaps out of busy time. Missing passes never become zeroes.
    pub fn write_ui_csv(&self, mut out: impl Write) -> std::io::Result<()> {
        writeln!(out, "frame,renderer_frame,pass_count,ui_busy_ns,ui_span_ns")?;
        let history = self.history.borrow();
        let mut rows: Vec<_> = history.iter().filter(|s| !s.gpu.truncated).collect();
        rows.sort_by_key(|s| s.id);
        for s in rows {
            if let Some((count, busy, span)) = ui_times(&s.timeline) {
                writeln!(out, "{},{},{count},{busy},{span}", s.id, s.gpu.frame)?;
            }
        }
        out.flush()
    }

    /// Raw measured pass intervals, relative to the first GPU timestamp
    /// in each frame. Subtract origin_ticks before multiplying by tick_ns
    /// when comparing samples on the same device. Neither uses host time.
    pub fn write_timeline(&self, mut output: impl Write) -> std::io::Result<()> {
        writeln!(
            output,
            "frame,renderer_frame,domain,pass,start_ns,end_ns,truncated,origin_ticks,tick_ns"
        )?;
        let samples = self.history.borrow();
        let mut rows: Vec<_> = samples.iter().collect();
        rows.sort_by_key(|s| s.id);
        for sample in rows {
            let incomplete =
                sample.gpu.truncated || sample.timeline.iter().any(|r| r.end < r.start);
            for row in &sample.timeline {
                let domain = if row.view == super::UI { "ui" } else { "scene" };
                if row.start <= row.end {
                    writeln!(
                        output,
                        "{},{},{},\"{}\",{},{},{},{},{}",
                        sample.id,
                        sample.gpu.frame,
                        domain,
                        row.name.replace('"', "\"\""),
                        row.start,
                        row.end,
                        u8::from(incomplete),
                        row.origin_ticks,
                        row.tick_ns
                    )?;
                }
            }
        }
        output.flush()
    }

    /// Export completed samples, sorted by submission, outside the render loop.
    /// Span is from earliest GPU start to latest end. Pass times can overlap.
    pub fn write_csv(&self, mut output: impl Write) -> std::io::Result<()> {
        writeln!(
            output,
            "frame,renderer_frame,viewport,pass,count,gpu_ns,span_ns,truncated"
        )?;
        let samples = self.history.borrow();
        let mut rows: Vec<_> = samples.iter().collect();
        rows.sort_by_key(|s| s.id);
        for s in rows {
            let span = s.span_ns.map(|n| n.to_string()).unwrap_or_default();
            for (view, v) in s.gpu.views.iter().enumerate() {
                for p in &v.passes {
                    writeln!(
                        output,
                        "{},{},{},\"{}\",{},{},{},{}",
                        s.id,
                        s.gpu.frame,
                        view,
                        p.name.replace('"', "\"\""),
                        p.count,
                        p.gpu_nanos,
                        span,
                        u8::from(s.gpu.truncated)
                    )?;
                }
            }
        }
        output.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ui_busy_time_ignores_gaps_and_never_double_counts() {
        let raw: Vec<_> = [20u64, 30, 10, 22, 40, 45, 1, 55]
            .into_iter()
            .flat_map(u64::to_ne_bytes)
            .collect();
        let mut rows = timeline(
            &[
                (super::super::UI, String::new()),
                (super::super::UI, String::new()),
                (super::super::UI, String::new()),
                (0, String::new()),
            ],
            &raw,
            1.,
        );
        assert_eq!(ui_times(&rows), Some((3, 25, 35)));
        rows[0].end = 0;
        assert_eq!(ui_times(&rows), None);
        assert_eq!(ui_times(&rows[3..]), None);
    }

    #[test]
    fn ui_may_overlap_views_without_extending_the_scene_budget() {
        let origin = 1u64 << 55;
        let raw: Vec<_> = [2, 12, 5, 20, 10, 28]
            .into_iter()
            .flat_map(|n| (origin + n).to_ne_bytes())
            .collect();
        let rows = timeline(
            &[
                (0, "scene".into()),
                (0, "overlap".into()),
                (super::super::UI, "UI".into()),
            ],
            &raw,
            2.,
        );
        assert_eq!(scene_span(&rows), Some(36));
        assert_eq!(rows[2].end, 52);
        assert_eq!(rows[2].origin_ticks, origin + 2);
        assert_eq!(rows[2].tick_ns, 2.);
        let later: Vec<_> = [24, 42]
            .into_iter()
            .flat_map(|n| (origin + n).to_ne_bytes())
            .collect();
        let next = timeline(&[(0, "next".into())], &later, 2.);
        let delta = next[0].origin_ticks - rows[0].origin_ticks;
        assert_eq!(rows[2].end - delta * 2, 8);
        assert_eq!(scene_span(&rows[2..]), None);
    }
    #[test]
    fn completed_samples_are_ordered_and_truncated_spans_are_missing() {
        let capture = GpuPassCapture::default();
        for id in [3, 1] {
            let mut gpu = ViewportGpuFrame {
                frame: id + 4,
                truncated: id == 3,
                views: Vec::new(),
            };
            gpu.views.push(xrack_runtime::ViewportGpuStats {
                id: None,
                path: vec![],
                gpu_nanos: 11,
                passes: vec![xrack_runtime::ViewportGpuPass {
                    name: "AO,\"test\"".into(),
                    count: 2,
                    gpu_nanos: 11,
                }],
            });
            Request {
                frame: id,
                history: Rc::downgrade(&capture.history),
            }
            .publish(&gpu, Some(13), Vec::new());
        }
        let mut out = Vec::new();
        capture.write_csv(&mut out).unwrap();
        let csv = String::from_utf8(out).unwrap();
        assert_eq!(
            csv.lines().nth(1),
            Some("1,5,0,\"AO,\"\"test\"\"\",2,11,13,0")
        );
        assert!(csv.ends_with("3,7,0,\"AO,\"\"test\"\"\",2,11,,1\n"));
    }
}
