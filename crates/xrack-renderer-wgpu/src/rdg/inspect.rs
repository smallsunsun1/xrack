//! Opt-in capture. The normal path does not construct labels or graph dumps.
use super::*;
mod history;
pub use history::FrameHistory;
use std::cell::RefCell;
thread_local! {
    static ACTIVE:RefCell<Option<Vec<(String,Plan)>>>=const{RefCell::new(None)};
    static IMAGES:RefCell<Option<ImageTrace>>=const{RefCell::new(None)};
}

#[derive(Default)]
struct ImageTrace {
    graph: FrameGraph,
    targets: std::collections::HashMap<wgpu::Texture, Resource>,
}
impl ImageTrace {
    fn resource(&mut self, t: &wgpu::Texture, imported: bool) -> Resource {
        let index = self.targets.len();
        *self.targets.entry(t.clone()).or_insert_with(|| {
            let kind = Kind::Image {
                size: [t.width(), t.height()],
                layers: t.depth_or_array_layers(),
                mips: t.mip_level_count(),
                format: t.format(),
            };
            self.graph.resource(
                format!(
                    "{} {index} · {}×{}",
                    if imported { "input" } else { "target" },
                    t.width(),
                    t.height()
                ),
                kind,
                imported,
            )
        })
    }
}
pub(crate) fn record_images<'a>(
    name: &str,
    pipe: Pipe,
    reads: impl Iterator<Item = &'a wgpu::TextureView>,
    output: &wgpu::TextureView,
) {
    IMAGES.with_borrow_mut(|slot| {
        let Some(trace) = slot else { return };
        let mut uses: Vec<_> = reads
            .map(|v| trace.resource(v.texture(), true).all(Access::Sample))
            .collect();
        let access = if pipe == Pipe::Compute {
            Access::StorageWrite
        } else {
            Access::Color
        };
        uses.push(trace.resource(output.texture(), false).all(access));
        trace.graph.pass(name, pipe, uses, true);
    });
}
pub(crate) fn active() -> bool {
    ACTIVE.with_borrow(Option::is_some)
}
pub(crate) fn observe(scope: &str, plan: &Plan) {
    ACTIVE.with_borrow_mut(|slot| {
        if let Some(plans) = slot {
            plans.push((scope.to_owned(), plan.clone()))
        }
    });
}
pub struct Insights {
    pub feedback: Vec<EffectFeedback>,
    timeline: Vec<(String, String, u64, u64)>,
    pub graphs: Vec<(String, Plan)>,
    pub timings: crate::FeatureReport,
}
pub fn capture<T>(work: impl FnOnce() -> T) -> (T, Insights) {
    struct Guard(Option<Vec<(String, Plan)>>, Option<ImageTrace>);
    impl Drop for Guard {
        fn drop(&mut self) {
            ACTIVE.set(self.0.take());
            IMAGES.set(self.1.take());
        }
    }
    let _guard = Guard(
        ACTIVE.replace(Some(Vec::new())),
        IMAGES.replace(Some(ImageTrace::default())),
    );
    let (value, timings) = crate::measure_render_features(work);
    if let Some(trace) = IMAGES.take()
        && !trace.graph.tasks.is_empty()
    {
        match trace.graph.compile(false) {
            Ok(plan) => observe("recorded effect images", &plan),
            Err(e) => tracing::warn!(%e,"effect capture could not reconstruct graph"),
        }
    }
    (
        value,
        Insights {
            feedback: Vec::new(),
            timeline: Vec::new(),
            graphs: ACTIVE.take().unwrap_or_default(),
            timings,
        },
    )
}
impl Plan {
    pub fn json(&self) -> serde_json::Value {
        use serde_json::json;
        let tasks:Vec<_>=self.passes.iter().map(|p|{
            let transitions:Vec<_>=p.barriers.iter().map(|b|json!({
                "resource":b.resource.0,"start":b.range.start,"end":b.range.end,
                "from":b.from.map(|s|format!("{s:?}")),"to":format!("{:?}",b.to),"alias":b.alias.map(|v|v.0)
            })).collect();
            json!({"id":p.index,"label":p.name,"pipe":format!("{:?}",p.pipe),"wave":p.wave,
                   "dependencies":p.dependencies,"waits":p.waits,"transitions":transitions})
        }).collect();
        let resources:Vec<_>=self.resources.iter().enumerate().filter_map(|(i,r)|{
            let r=r.as_ref()?;
            Some(json!({"id":i,"label":r.name,"first":r.first,"last":r.last,"slot":r.slot,"bytes":r.bytes}))
        }).collect();
        json!({"tasks":tasks,"resources":resources,"logical_bytes":self.logical_bytes,
            "allocated_bytes":self.allocated_bytes, "baseline_bytes":self.baseline_bytes,
            "schedules_tested":self.schedules_tested,"lower_bound_bytes":self.lower_bound_bytes,
            "minimum_storage_proven":self.minimum_storage_proven()})
    }
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
impl Insights {
    /// Attach the most recently observed policies. No GPU waits or cache I/O.
    pub fn attach_feedback(&mut self, renderer: &crate::Renderer) {
        self.feedback = renderer.specialization_feedback();
    }
    /// Attach a completed capture with the same caller-supplied frame ID.
    /// Incomplete and truncated readings never become zero-length intervals.
    pub fn attach_gpu(&mut self, samples: &crate::GpuPassCapture, id: u64) -> usize {
        self.timeline = samples.intervals(id);
        self.timings.poll();
        self.timeline.len()
    }
    pub fn json(&self) -> serde_json::Value {
        use serde_json::json;
        let graphs: Vec<_> = self
            .graphs
            .iter()
            .map(|(name, plan)| json!({"scope":name,"plan":plan.json()}))
            .collect();
        let samples:Vec<_>=self.timings.samples.iter().map(|s|json!({
            "view":s.viewport,"name":s.name,"route":s.route,"cpu_ns":s.cpu_nanos,"gpu_ns":s.gpu_nanos,
            "passes":s.passes,"allocated_bytes":s.allocated_bytes
        })).collect();
        let timeline:Vec<_>=self.timeline.iter().map(|(domain,name,start,end)|
            json!({"domain":domain,"name":name,"start_ns":start,"end_ns":end})).collect();
        let feedback:Vec<_>=self.feedback.iter().map(|v|json!({
            "family":v.family,"workload":format!("{:016x}",v.workload),"extent":v.size,"program":v.program,
            "settled":v.settled,"restored":v.restored,"kernel_ns":v.kernel_ns,"frame_ns":v.frame_ns,
            "warming":v.warming,"deferred":v.deferred,
            "samples":v.accepted,"rejected":v.rejected,"switches":v.switches,"frame_vetoes":v.vetoes,"retests":v.retests
        })).collect();
        json!({"format":"xrack.rdg.v1","graphs":graphs,"samples":samples,"timeline":timeline,"feedback":feedback})
    }
    /// Standalone HTML, including resource lifetimes, physical slots, usage
    /// transitions, queue waits and measured (rather than estimated) timings.
    pub fn html(&self) -> String {
        let mut out = String::from(
            r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>XRack · Render graph</title>
<style>body{background:#101820;color:#e3f2fd;font:15px system-ui;max-width:1160px;margin:32px auto;padding:0 20px}h1{color:#9de7da}summary{cursor:pointer;font-size:18px;padding:12px;background:#203444}details{margin:18px 0}table{border-collapse:collapse;width:100%}td,th{padding:7px;text-align:left;border-bottom:1px solid #2d414c}td:last-child{min-width:190px}b{display:block;height:12px;border-radius:3px;background:#66d6be}code{color:#93ccff}pre{overflow:auto}small{color:#b1c7d5}</style><h1>XRack · Render graph</h1><h2>Recorded features</h2><table><tr><th>Name<th>Route<th>Passes<th>CPU μs<th>GPU μs</tr>"#,
        );
        for s in &self.timings.samples {
            out.push_str(&format!(
                "<tr><td>{}<td>{}<td>{}<td>{:.2}<td>{}</tr>",
                escape(&s.name),
                escape(s.route),
                s.passes.map_or("—".into(), |n| n.to_string()),
                s.cpu_nanos as f64 / 1e3,
                s.gpu_nanos
                    .map_or("—".into(), |n| format!("{:.2}", n as f64 / 1e3))
            ));
        }
        if !self.feedback.is_empty() {
            out.push_str("</table><h2>GPU specialization</h2><table><tr><th>Family<th>Extent<th>Program<th>State<th>Region μs<th>Frame μs<th>Valid / invalid / deferred<th>Switches / vetoes / retests</tr>");
            let us =
                |t: Option<u64>| t.map_or("—".to_owned(), |v| format!("{:.2}", v as f64 / 1000.));
            for v in &self.feedback {
                out.push_str(&format!(
                    "<tr><td>{}<td>{}×{}<td>{}<td>{}{}<td>{}<td>{}<td>{} / {} / {}<td>{} / {} / {}</tr>",
                    escape(v.family),
                    v.size[0],
                    v.size[1],
                    escape(v.program),
                    if v.warming {
                        "prewarming"
                    } else if v.settled {
                        "stable"
                    } else {
                        "sampling"
                    },
                    if v.restored { " · restored" } else { "" },
                    us(v.kernel_ns),
                    us(v.frame_ns),
                    v.accepted,
                    v.rejected,
                    v.deferred,
                    v.switches,
                    v.vetoes,
                    v.retests
                ));
            }
        }
        if let Some(end) = self.timeline.iter().map(|r| r.3).max().filter(|n| *n > 0) {
            out.push_str(&format!("</table><h2>GPU timeline · {:.3} ms</h2><table><tr><th>Scope<th>Pass<th>Duration μs<th>Relative GPU time</tr>",end as f64/1e6));
            for (scope, name, start, stop) in &self.timeline {
                let x = 100. * *start as f64 / end as f64;
                let w = 100. * (stop - start) as f64 / end as f64;
                out.push_str(&format!("<tr><td>{}<td>{}<td>{:.2}<td><b style='background:#89baff;margin-left:{x:.4}%;width:{w:.4}%' title='{start}–{stop} ns'></b></tr>",escape(scope),escape(name),(stop-start) as f64/1000.));
            }
        }
        out.push_str("</table><h2>Pass dependencies and resource lifetimes</h2><small>Bars span scheduled passes. Byte counts refer to each graph's logical allocations, excluding imports. GPU timings are absent when unavailable.</small>");
        for (scope, plan) in &self.graphs {
            if let Some(floor) = plan.lower_bound_bytes {
                out.push_str(&format!(
                    "<p>{} · {} schedules checked · {} → {} bytes of transient storage · lower bound {floor} bytes · {}</p>",
                    escape(scope),
                    plan.schedules_tested,
                    plan.baseline_bytes,
                    plan.allocated_bytes,
                    if plan.minimum_storage_proven() {"minimum reached"}else{"minimum unproven"}
                ));
            }
            out.push_str(&format!("<details open><summary>{} · {} passes · {} slots · {} bytes</summary><table><tr><th>Pass<th>Pipe<th>Wave<th>Inputs<th>Waits<th>Transitions</tr>",escape(scope),plan.passes.len(),plan.slots.len(),plan.allocated_bytes));
            for p in &plan.passes {
                out.push_str(&format!(
                    "<tr><td>{} {}<td>{:?}<td>{}<td>{:?}<td>{:?}<td>{}</tr>",
                    p.index,
                    escape(&p.name),
                    p.pipe,
                    p.wave,
                    p.dependencies,
                    p.waits,
                    p.barriers.len()
                ));
            }
            out.push_str("</table><table><tr><th>Resource<th>Slot<th>Bytes<th>Lifetime</tr>");
            let n = plan.passes.len().max(1);
            for r in plan.resources.iter().flatten() {
                let left = 100. * r.first as f64 / n as f64;
                let width = 100. * ((r.last + 1).min(n) - r.first) as f64 / n as f64;
                out.push_str(&format!("<tr><td>{}<td>{}<td>{}<td><b title='{}–{}' style='margin-left:{left:.2}%;width:{width:.2}%'></b></tr>",escape(&r.name),r.slot.map_or("—".into(),|s|s.to_string()),r.bytes,r.first,r.last));
            }
            out.push_str(&format!("</table><details><summary>Transition details</summary><pre>{}</pre></details></details>",escape(&format!("{:#}",plan.json()))));
        }
        out.push_str("</html>");
        out
    }
}
