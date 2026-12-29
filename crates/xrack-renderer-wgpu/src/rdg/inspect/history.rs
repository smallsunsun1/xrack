//! Bounded per-renderer capture. Command encoding never waits for a sample.
use super::{Insights, PipelineCoverage, capture};
use crate::{GpuPassCapture, Renderer};
use std::collections::VecDeque;

struct Frame {
    id: u64,
    report: Insights,
    coverage: PipelineCoverage,
    #[cfg(all(xrg_experiment, xrg_live))]
    joint_trial: Option<&'static str>,
    #[cfg(all(xrg_experiment, xrg_live))]
    joint_replay: Option<&'static str>,
}
pub struct FrameHistory {
    frames: VecDeque<Frame>,
    samples: GpuPassCapture,
    capacity: usize,
    next: u64,
}
impl FrameHistory {
    pub fn new(capacity: usize) -> Self {
        Self {
            frames: VecDeque::new(),
            samples: GpuPassCapture::default(),
            capacity: capacity.clamp(1, 256),
            next: 1,
        }
    }
    /// Wrap exactly one draw in the capture. Use one history per renderer.
    pub fn record<T>(&mut self, r: &mut Renderer, draw: impl FnOnce(&mut Renderer) -> T) -> T {
        self.poll(r);
        let id = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        self.samples.sample(r, id, 1);
        let before = r.screen_pipeline_coverage();
        let (out, mut report) = capture(|| draw(r));
        report.attach_feedback(r);
        let p = r.screen_pipeline_coverage();
        let coverage = PipelineCoverage {
            draws: p.draws - before.draws,
            cached: p.cached - before.cached,
            requested: p.requested - before.requested,
            prewarmed: p.prewarmed - before.prewarmed,
            cold: p.cold - before.cold,
            late: p.late - before.late,
        };
        if self.frames.len() == self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(Frame {
            id,
            report,
            coverage,
            #[cfg(all(xrg_experiment, xrg_live))]
            joint_trial: r.specializations.joint_trial(),
            #[cfg(all(xrg_experiment, xrg_live))]
            joint_replay: r.specializations.joint_replay(),
        });
        out
    }
    /// Poll after the usual device progress call. Unavailable timings stay blank.
    pub fn poll(&mut self, r: &mut Renderer) {
        r.poll_viewport_gpu_timing();
        for f in &mut self.frames {
            f.report.timings.poll();
            if f.report.timeline.is_empty() {
                f.report.attach_gpu(&self.samples, f.id);
            }
        }
    }
    pub fn latest(&self) -> Option<&Insights> {
        self.frames.back().map(|f| &f.report)
    }
    pub fn json(&self) -> serde_json::Value {
        use serde_json::json;
        let frames:Vec<_>=self.frames.iter().map(|f|{
            let mut obj=f.report.json();
            let p=f.coverage;
            obj["id"]=json!(f.id);
            #[cfg(all(xrg_experiment,xrg_live))]
            if let Some(selected)=f.joint_trial {
                obj["joint_trial"]=json!(selected);
            }
            #[cfg(all(xrg_experiment,xrg_live))]
            if let Some(selected)=f.joint_replay {obj["joint_replay"]=json!(selected);}
            obj["screen_pso"]=json!({"draws":p.draws,"cached":p.cached,"requested":p.requested,"prewarmed":p.prewarmed,"cold":p.cold,"late":p.late});
            obj
        }).collect();
        json!({"format":"xrack.history.v2","frames":frames})
    }
    /// Standalone interactive viewer. All captured strings are text, never markup.
    pub fn html(&self) -> String {
        super::viewer::render(&self.json())
    }

    /// Compare captured frame IDs even when the ring has wrapped.
    pub fn compare(&self, current: u64, reference: u64) -> Option<serde_json::Value> {
        let find = |id| self.frames.iter().find(|f| f.id == id).map(|f| &f.report);
        Some(find(current)?.compare(find(reference)?))
    }
}
