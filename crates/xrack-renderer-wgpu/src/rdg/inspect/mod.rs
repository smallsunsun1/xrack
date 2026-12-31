//! Opt-in capture. The normal path does not construct labels or graph dumps.
use super::*;
mod access;
mod analysis;
pub(crate) mod frame;
mod history;
mod request;
pub use request::CaptureRequest;
pub(crate) use request::requested;
mod viewer;
pub use analysis::GpuSpan;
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
            .map(|v| {
                frame::sample_images([v]);
                trace.resource(v.texture(), true).all(Access::Sample)
            })
            .collect();
        let access = if pipe == Pipe::Compute {
            frame::storage_result(output);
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
pub(in crate::rdg) fn observe_submission(plan: Plan) {
    ACTIVE.with_borrow_mut(|slot| {
        if let Some(plans) = slot {
            plans.push(("queue submission".into(), plan))
        }
    });
}
pub struct Insights {
    pub previews: Vec<serde_json::Value>,
    workers: Vec<frame::WindowReceipt>,
    receipts: Vec<QueueTiming>,
    pub events: Vec<serde_json::Value>,
    pub issues: Vec<String>,
    pub feedback: Vec<crate::specialization::Feedback>,
    timeline: Vec<(String, String, u64, u64)>,
    pub graphs: Vec<(String, Plan)>,
    pub timings: crate::FeatureReport,
}
pub fn capture<T>(work: impl FnOnce() -> T) -> (T, Insights) {
    capture_at(std::time::Instant::now(), work)
}
fn capture_at<T>(origin: std::time::Instant, work: impl FnOnce() -> T) -> (T, Insights) {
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
    let _trace = frame::enter(origin);
    let before = crate::PipelineActivity::current();
    let (value, timings) = crate::measure_render_features(work);
    let pipelines = crate::PipelineActivity::current().since(before);
    frame::event(|| {
        serde_json::json!({"type":"pso","requests":pipelines.requests,"creations":pipelines.creations,"creation_ns":pipelines.creation_ns,
        "lookup_ns":pipelines.request_ns,"ui_group_hits":pipelines.ui_group_hits,"ui_group_builds":pipelines.ui_group_builds})
    });
    let trace = frame::finish();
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
            previews: Vec::new(),
            workers: trace.workers,
            receipts: trace.receipts,
            events: trace.events,
            issues: trace.issues,
            feedback: Vec::new(),
            timeline: Vec::new(),
            graphs: ACTIVE.take().unwrap_or_default(),
            timings,
        },
    )
}
impl Plan {
    /// Logical identities survive copies made for receipts. Identically
    /// shaped submissions share labels, never a GPU timestamp domain.
    pub(in crate::rdg) fn trace_key(&self) -> String {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        for t in &self.passes {
            (
                t.index,
                &t.name,
                t.pipe as u8,
                t.on_compute,
                &t.dependencies,
            )
                .hash(&mut h);
            for u in &t.uses {
                (u.resource.0, &u.range, u.access as u8).hash(&mut h);
            }
        }
        for r in self.resources.iter().flatten() {
            (r.id.0, r.kind, &r.name, r.slot, r.residency).hash(&mut h);
        }
        format!("{:016x}", h.finish())
    }

    pub fn json(&self) -> serde_json::Value {
        self.describe(&[], &[])
    }
    fn describe(
        &self,
        timeline: &[(String, String, u64, u64)],
        commands: &[QueueCommand],
    ) -> serde_json::Value {
        use serde_json::json;
        let mut stats = self.metrics(timeline, commands);
        let by_id = self
            .passes
            .iter()
            .map(|p| (p.index, p))
            .collect::<BTreeMap<_, _>>();
        let mut traffic = access::Traffic::default();
        let weighted = !timeline.is_empty() && !stats["path"]["work_ns"].is_null();
        let tasks:Vec<_>=self.passes.iter().enumerate().map(|(i,p)|{
            let time=weighted.then(||timeline[i].3-timeline[i].2);
            let bytes=self.traffic(p);
            traffic.add(bytes);
            let causes=p.dependencies.iter().filter_map(|id|by_id.get(id)).flat_map(|prior|self.causes(prior,p)).collect::<Vec<_>>();
            let transitions:Vec<_>=p.barriers.iter().map(|b|json!({
                "resource":b.resource.0,"start":b.range.start,"end":b.range.end,
                "from":b.from.map(|s|format!("{s:?}")),"to":format!("{:?}",b.to),"alias":b.alias.map(|v|v.0)
            })).collect();
            let uses:Vec<_>=p.uses.iter().map(|u|{
                let units=self.lifetime(u.resource).map_or(0,|v|v.kind.units());
                json!({"resource":u.resource.0,"access":format!("{:?}",u.access),"start":u.range.start,"end":u.range.end.min(units)})
            }).collect();
            json!({"id":p.index,"gpu_ns":time,"uses":uses,"resolves":p.resolves.iter().map(|(a,b)|[a.0,b.0]).collect::<Vec<_>>(),"discard":p.discard.iter().map(|v|v.0).collect::<Vec<_>>(),"label":p.name,"pipe":format!("{:?}",p.pipe),"queue":if p.on_compute{"Compute"}else{"Primary"},"wave":p.wave,
                   "read_bytes":bytes.read,"write_bytes":bytes.written,"causes":causes,
                   "recorded":p.recorded,"order":format!("{:?}",p.order),"dependencies":p.dependencies,"waits":p.waits,"transitions":transitions})
        }).collect();
        let resources:Vec<_>=self.resources.iter().enumerate().filter_map(|(i,r)|{
            let r=r.as_ref()?;
            Some(json!({"id":i,"kind":format!("{:?}",r.kind),"units":r.kind.units(),"imported":r.imported,"residency":format!("{:?}",r.residency),"exported":r.exported,"label":r.name,"first":r.first,"last":r.last,"slot":r.slot,"bytes":r.bytes}))
        }).collect();
        let culled: Vec<_> = self
            .culled
            .iter()
            .map(|(id, name)| json!({"id":id,"label":name}))
            .collect();
        stats["read_bytes"] = json!(traffic.read);
        stats["memory"] = self.memory().json();
        stats["write_bytes"] = json!(traffic.written);
        stats["recorded"] = json!(self.passes.iter().filter(|p| p.recorded).count());
        json!({"plan_key":self.trace_key(),"timing_id":self.timing_id,"tasks":tasks,"metrics":stats,"culled":culled,"resources":resources,"logical_bytes":self.logical_bytes,
            "allocated_bytes":self.allocated_bytes, "baseline_bytes":self.baseline_bytes,
            "schedules_tested":self.schedules_tested,"lower_bound_bytes":self.lower_bound_bytes,
            "minimum_storage_proven":self.minimum_storage_proven()})
    }
}
impl crate::specialization::Feedback {
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "family":self.family,"workload":format!("{:016x}",self.workload),"extent":self.size,"program":self.program,
            "settled":self.settled,"restored":self.restored,"kernel_ns":self.kernel_ns,"frame_ns":self.frame_ns,
            "warming":self.warming,"deferred":self.deferred,
            "samples":self.accepted,"avoided":self.avoided,"rejected":self.rejected,"switches":self.switches,"frame_vetoes":self.vetoes,"retests":self.retests
        })
    }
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
    /// Query a captured handoff again after presentation to include the
    /// worker's record and preparation spans. This method never blocks.
    pub fn pending_workers(&self) -> usize {
        self.workers.iter().filter(|r| r.get().is_none()).count()
    }
    pub fn json(&self) -> serde_json::Value {
        use serde_json::json;
        let workers = self
            .workers
            .iter()
            .filter_map(frame::WindowReceipt::get)
            .collect::<Vec<_>>();
        let pending = self.workers.len() - workers.len();
        let mut pending_timings = 0usize;
        let mut measured = BTreeMap::new();
        let queue_events = self
            .receipts
            .iter()
            .chain(workers.iter().flat_map(|r| &r.receipts))
            .filter_map(|t| match t.poll() {
                Ok(Some(item)) => {
                    let event = item.event(t.id());
                    measured.insert(t.id(), item);
                    Some(event)
                }
                Ok(None) => {
                    pending_timings += 1;
                    None
                }
                Err(reason) => {
                    Some(json!({"type":"rejected_clock","timing_id":t.id(),"reason":reason}))
                }
            })
            .collect::<Vec<_>>();
        let events = self
            .events
            .iter()
            .chain(workers.iter().flat_map(|r| &r.events))
            .chain(&queue_events)
            .collect::<Vec<_>>();
        let issues = self
            .issues
            .iter()
            .chain(workers.iter().flat_map(|r| &r.issues))
            .collect::<Vec<_>>();
        let graphs: Vec<_> = self
            .graphs
            .iter()
            .chain(workers.iter().flat_map(|r| &r.graphs))
            .map(|(name, plan)| {
                let timings = if name == "frame attachments" {
                    self.timeline.as_slice()
                } else {
                    &[]
                };
                let phase = match name.strip_prefix("worker/").unwrap_or(name) {
                    "frame attachments" | "frame submissions" | "recorded effect images" => {
                        "observed"
                    }
                    "forward dependencies"
                    | "forward geometry"
                    | "view resources"
                    | "planned submission"
                    | "lighting and Bloom"
                    | "lighting and FXAA"
                    | "screen lighting" => "planned",
                    "submission" | "native heap" | "viewport heap" | "queue submission" => {
                        "submitted"
                    }
                    _ => "region",
                };
                let commands = plan
                    .timing_id
                    .and_then(|id| measured.get(&id))
                    .map_or(&[][..], |v| v.commands.as_slice());
                json!({"scope":name,"phase":phase,"plan":plan.describe(timings,commands)})
            })
            .collect();
        let samples:Vec<_>=self.timings.samples.iter().map(|s|json!({
            "view":s.viewport,"name":s.name,"route":s.route,"cpu_ns":s.cpu_nanos,"gpu_ns":s.gpu_nanos,
            "passes":s.passes,"allocated_bytes":s.allocated_bytes
        })).collect();
        let timeline:Vec<_>=self.timeline.iter().map(|(domain,name,start,end)|
            json!({"domain":domain,"name":name,"start_ns":start,"end_ns":end})).collect();
        let feedback: Vec<_> = self.feedback.iter().map(|v| v.json()).collect();
        json!({"format":"xrack.rdg.v4","gpu":self.gpu_span().map(GpuSpan::json),"events":events,"issues":issues,"pending_workers":pending,"pending_timings":pending_timings,"graphs":graphs,"samples":samples,"timeline":timeline,"feedback":feedback,"previews":self.previews})
    }
    #[cfg(test)]
    pub(crate) fn test_folder() -> Result<Option<std::path::PathBuf>, String> {
        let Some(path) = std::env::var_os("XRACK_RDG_CAPTURE_DIR") else {
            return Ok(None);
        };
        let path = std::path::PathBuf::from(path);
        std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(Some(path))
    }
    #[cfg(test)]
    pub(crate) fn save_test(&self, name: &str) -> Result<(), String> {
        let Some(path) = Self::test_folder()? else {
            return Ok(());
        };
        std::fs::write(path.join(format!("{name}.html")), self.html())
            .map_err(|e| e.to_string())?;
        std::fs::write(path.join(format!("{name}.json")), self.json().to_string())
            .map_err(|e| e.to_string())
    }
    /// Render a single frame with the same controls as the history view.
    pub fn html(&self) -> String {
        let mut frame = self.json();
        frame["id"] = serde_json::json!(1);
        viewer::render(&serde_json::json!({"format":"xrack.history.v4","frames":[frame]}))
    }
}
