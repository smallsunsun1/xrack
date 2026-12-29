//! Scoped CPU recording statistics and optional asynchronous GPU intervals.
use crate::viewport_gpu_timing::profile::FeatureSpan;
use std::{cell::RefCell, sync::mpsc};
use web_time::Instant;

#[derive(Debug)]
pub struct FeatureSample {
    pub viewport: Option<String>,
    pub name: String,
    pub route: &'static str,
    pub cpu_nanos: u128,
    pub gpu_nanos: Option<u64>,
    pub passes: Option<u64>,
    pub allocated_bytes: u64,
    pending: Option<mpsc::Receiver<Option<u64>>>,
}

#[derive(Debug, Default)]
pub struct FeatureReport {
    pub samples: Vec<FeatureSample>,
}

impl FeatureReport {
    /// Poll after Renderer::poll_viewport_gpu_timing. A missing timestamp
    /// stays absent. Returns the number of intervals still in flight.
    pub fn poll(&mut self) -> usize {
        let mut waiting = 0;
        for sample in &mut self.samples {
            if let Some(reply) = &sample.pending {
                match reply.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => {
                        waiting += 1;
                        continue;
                    }
                    Ok(value) => sample.gpu_nanos = value,
                    Err(mpsc::TryRecvError::Disconnected) => {}
                }
                sample.pending = None;
            }
        }
        waiting
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<FeatureReport>> = const { RefCell::new(None) };
    static VIEW: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub(crate) struct ViewScope(Option<String>);
impl Drop for ViewScope {
    fn drop(&mut self) {
        VIEW.set(self.0.take());
    }
}

pub(crate) fn viewport(id: Option<&str>) -> Option<ViewScope> {
    active().then(|| ViewScope(VIEW.replace(id.map(str::to_owned))))
}

pub(crate) fn decision(name: &str, route: &'static str) {
    if let Some(marker) = begin(name) {
        marker.finish(route, 0, 0);
    }
}

/// Scope a frame or a small group of calls. Fused features share a single
/// sample. No GPU waits, submissions or timestamp queries are forced.
pub fn measure_render_features<T>(work: impl FnOnce() -> T) -> (T, FeatureReport) {
    struct Restore(Option<FeatureReport>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.set(self.0.take());
        }
    }
    let _restore = Restore(ACTIVE.replace(Some(FeatureReport::default())));
    let value = work();
    let mut report = ACTIVE.take().unwrap_or_default();
    report.poll();
    (value, report)
}

pub(crate) fn active() -> bool {
    ACTIVE.with_borrow(Option::is_some)
}

pub(crate) struct Marker {
    start: Instant,
    name: String,
    span: Option<FeatureSpan>,
}

pub(crate) fn begin(name: &str) -> Option<Marker> {
    active().then(|| Marker {
        name: name.into(),
        span: FeatureSpan::start(),
        start: Instant::now(),
    })
}

impl Marker {
    pub fn finish(self, route: &'static str, passes: impl Into<Option<u64>>, allocated_bytes: u64) {
        let cpu_nanos = self.start.elapsed().as_nanos();
        let span = self.span.and_then(FeatureSpan::finish);
        ACTIVE.with_borrow_mut(|current| {
            if let Some(report) = current {
                report.samples.push(FeatureSample {
                    viewport: VIEW.with_borrow(Clone::clone),
                    name: self.name,
                    route,
                    cpu_nanos,
                    gpu_nanos: None,
                    passes: passes.into().or_else(|| span.as_ref().map(|s| s.0)),
                    allocated_bytes,
                    pending: span.map(|s| s.1),
                });
            }
        });
    }
}

pub(crate) fn record<T>(name: &str, route: &'static str, work: impl FnOnce() -> T) -> T {
    let marker = begin(name);
    let result = work();
    if let Some(marker) = marker {
        marker.finish(route, None, 0);
    }
    result
}
