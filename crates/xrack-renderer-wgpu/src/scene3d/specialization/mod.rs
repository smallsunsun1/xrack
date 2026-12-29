//! Device-local specialization of interchangeable implementations.
//! Families describe legal choices. The controller owns measurements,
//! hysteresis, caching and one shared calibration turn per frame.
use crate::viewport_gpu_timing::profile::Probe;
use std::{cell::RefCell, hash::Hash, rc::Rc};
#[cfg(xrg_experiment)]
mod compiled;
#[cfg(xrg_experiment)]
pub(crate) use compiled::Prepared;
mod controller;
#[cfg(all(xrg_experiment, xrg_live))]
pub(crate) mod joint;
#[cfg(all(xrg_experiment, xrg_live))]
pub(crate) use compiled::FrameCheck;
mod race;

#[derive(Clone, Copy)]
pub(crate) enum Stage {
    #[cfg(all(xrg_experiment, xrg_live))]
    Soften,
    Highlights,
    Screen,
}
pub(crate) use controller::Decision;
use controller::{Controller, signature};

/// A renderer-local observation. GPU durations are medians from the last
/// complete comparison, never CPU estimates or missing samples filled with zero.
#[derive(Clone, Debug)]
pub struct Feedback {
    pub family: &'static str,
    pub workload: u64,
    pub size: [u32; 2],
    pub program: &'static str,
    pub kernel_ns: Option<u64>,
    pub frame_ns: Option<u64>,
    pub settled: bool,
    pub warming: bool,
    pub deferred: u32,
    pub restored: bool,
    pub switches: u32,
    pub vetoes: u32,
    pub retests: u32,
    pub accepted: u32,
    pub rejected: u32,
}

pub(crate) const OFFLINE: &str = "offline effects";

#[derive(Clone, Copy)]
pub(crate) struct Request {
    pub family: &'static str,
    pub size: [u32; 2],
    pub key: u64,
    pub labels: [&'static str; 3],
    pub preferred: usize,
    pub eligible: u8,
    pub warming: [bool; 3],
    pub whole: bool,
}

/// Two or three image-equivalent choices. Supply only implementations that
/// the device and the current inputs support. The first is the safe default.
/// Use a new revision whenever the meaning of a candidate changes.
#[derive(Clone, Copy)]
pub struct Family<T: Copy> {
    name: &'static str,
    revision: u32,
    choices: [(&'static str, T); 3],
    mask: u8,
}
impl<T: Copy> Family<T> {
    pub fn new(
        name: &'static str,
        revision: u32,
        default: (&'static str, T),
        alternate: (&'static str, T),
    ) -> Self {
        Self {
            name,
            revision,
            choices: [default, alternate, default],
            mask: 3,
        }
    }
    pub fn with_third(mut self, third: (&'static str, T)) -> Self {
        self.choices[2] = third;
        self.mask = 7;
        self
    }
    fn request(&self, size: [u32; 2], workload: impl Hash, whole: bool) -> Request {
        let labels = self.choices.map(|(name, _)| name);
        let key = signature((
            "family-v1",
            std::any::type_name::<T>(),
            self.name,
            self.revision,
            labels,
            self.mask,
            size,
            whole,
            workload,
        ));
        Request {
            family: self.name,
            labels,
            eligible: self.mask,
            preferred: 0,
            size,
            key,
            warming: [false; 3],
            whole,
        }
    }
    /// Select from whole-frame GPU durations. Call once per workload in a
    /// renderer viewport scope, before encoding. The caller must execute the
    /// returned choice. Outside a supported scope this returns the default.
    pub fn choose_frame(&self, size: [u32; 2], workload: impl Hash) -> T {
        self.whole(size, workload)
            .map_or(self.choices[0].1, |v| v.value)
    }
    /// Encode one choice and measure its contiguous XRack-tracked passes,
    /// for example those opened with `SceneExtensionRender::begin_color_pass`.
    /// The callback runs exactly once, even when timing is unavailable. Errors
    /// propagate and empty, failed or truncated regions yield no valid sample.
    pub fn record_region<R, E>(
        &self,
        size: [u32; 2],
        workload: impl Hash,
        record: impl FnOnce(T) -> Result<R, E>,
    ) -> Result<R, E> {
        let Some(selected) = self.measure(size, workload, [1; 3]) else {
            return record(self.choices[0].1);
        };
        let result = record(selected.value);
        if result.is_ok()
            && let Some(probe) = selected.probe
        {
            probe.finish_region();
        }
        result
    }
    pub(crate) fn whole(&self, size: [u32; 2], workload: impl Hash) -> Option<Selection<T>> {
        self.pick(size, workload, [1; 3], true, None)
    }
    /// Compare exact pass ranges. A zero pass count requests an unmeasured
    /// warm-up of that choice without giving its timing to another candidate.
    pub(crate) fn measure(
        &self,
        size: [u32; 2],
        workload: impl Hash,
        counts: [usize; 3],
    ) -> Option<Selection<T>> {
        self.pick(size, workload, counts, false, None)
    }
    pub(crate) fn measure_stage(
        &self,
        stage: Stage,
        size: [u32; 2],
        workload: impl Hash,
        counts: [usize; 3],
    ) -> Option<Selection<T>> {
        self.pick(size, workload, counts, false, Some(stage))
    }
    fn pick(
        &self,
        size: [u32; 2],
        workload: impl Hash,
        counts: [usize; 3],
        whole: bool,
        _stage: Option<Stage>,
    ) -> Option<Selection<T>> {
        let frame = ACTIVE.with_borrow(Clone::clone)?;
        let mut controller = frame.service.0.try_borrow_mut().ok()?;
        let request = self.request(size, workload, whole);
        let decision = controller.choose(&frame.device, request);
        #[cfg(all(xrg_experiment, xrg_live))]
        let decision = {
            let mut d = decision;
            if let Some(stage) = _stage {
                controller.composition.register(stage, &mut d);
            }
            d
        };
        let index = decision.order[0];
        let count = counts[index];
        if count == 0 {
            controller.prime_history(decision);
        }
        let probe = controller.begin(&frame.device, frame.period, count, decision);
        Some(Selection {
            value: self.choices[index].1,
            probe,
            medians: decision.medians,
        })
    }
}

pub(crate) struct Selection<T> {
    pub value: T,
    pub probe: Option<Probe>,
    pub medians: Option<[u64; 3]>,
}
impl<T> Selection<T> {
    pub(crate) fn timed_samples(&self) -> u64 {
        let choices = self
            .medians
            .unwrap_or_default()
            .into_iter()
            .filter(|&t| t != 0)
            .count();
        choices.saturating_sub(1) as u64 * race::TIMED_PER_COMPARISON
    }
}

#[test]
fn specialization_families_isolate_keys_and_fall_back_without_a_scope() {
    let pair = Family::new("plugin/blur", 1, ("row", 0), ("tile", 1));
    let size = [512, 512];
    let key = pair.request(size, 3, false).key;
    let mut revised = pair;
    revised.revision += 1;
    for other in [
        pair.request(size, 3, true),
        pair.request(size, 4, false),
        pair.request([512, 513], 3, false),
        pair.with_third(("fused", 2)).request(size, 3, false),
        revised.request(size, 3, false),
    ] {
        assert_ne!(key, other.key);
    }
    assert_eq!(pair.choose_frame(size, 3), 0);
    let mut calls = 0;
    let result = pair.record_region(size, 3, |choice| {
        calls += 1;
        Err::<(), _>(choice)
    });
    assert_eq!((result, calls), (Err(0), 1));
}

#[derive(Default, Clone)]
pub(crate) struct Service(Rc<RefCell<Controller>>);
impl crate::Renderer {
    pub(crate) fn begin_specializations(
        &mut self,
        reserved: bool,
    ) -> crate::specialization::FrameScope {
        self.specializations.enter(
            &self.device,
            &self.queue,
            &mut self.viewport_gpu_timing,
            reserved,
        )
    }
    /// Feedback for all managed specialization families, most recent first.
    pub fn specialization_feedback(&self) -> Vec<crate::specialization::Feedback> {
        self.specializations.feedback()
    }
    /// Compatibility view limited to registered offline image kernels.
    pub fn effect_feedback(&self) -> Vec<crate::rdg::EffectFeedback> {
        self.specialization_feedback()
            .into_iter()
            .filter(|e| e.family == OFFLINE)
            .collect()
    }
}

#[derive(Clone)]
struct Active {
    service: Service,
    device: wgpu::Device,
    period: f32,
}
thread_local! {
    static ACTIVE:RefCell<Option<Active>>=const{RefCell::new(None)};
}
#[must_use]
pub(crate) struct FrameScope(Option<Active>);
#[cfg(all(test, xrg_experiment))]
pub(crate) fn previous() -> bool {
    ACTIVE.with_borrow(|s| s.as_ref().is_some_and(|s| s.service.0.borrow().previous))
}
impl Drop for FrameScope {
    fn drop(&mut self) {
        ACTIVE.set(self.0.take())
    }
}
impl Service {
    #[cfg(all(test, xrg_experiment, xrg_live, not(target_family = "wasm")))]
    pub(crate) fn previous(&self) {
        self.0.borrow_mut().previous = true;
    }
    #[cfg(all(test, xrg_experiment, xrg_live, not(target_family = "wasm")))]
    pub(crate) fn reuse_hits(&self) -> u32 {
        self.0.borrow().reuse_hits
    }
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(crate) fn started(&self) -> u32 {
        self.0.borrow().trials
    }
    #[cfg(all(test, xrg_experiment, xrg_live))]
    pub(crate) fn independent(&self) {
        self.0.borrow_mut().independent = true;
    }
    pub(crate) fn open(&self, d: &wgpu::Device) {
        self.0.borrow_mut().open(d)
    }
    pub(crate) fn enter(
        &self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        timer: &mut crate::viewport_gpu_timing::ViewportGpuTimer,
        reserved: bool,
    ) -> FrameScope {
        let supported =
            crate::rdg::adaptive() && d.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let timing = self.0.borrow_mut().start_frame(reserved);
        if supported && timing {
            timer.measure_effects();
        }
        let frame = supported.then(|| Active {
            service: self.clone(),
            device: d.clone(),
            period: q.get_timestamp_period(),
        });
        FrameScope(ACTIVE.replace(frame))
    }
    pub(crate) fn select(&self, d: &wgpu::Device, request: Request) -> Decision {
        self.0.borrow_mut().choose(d, request)
    }
    pub(crate) fn begin(
        &self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        choice: Decision,
    ) -> Option<Probe> {
        self.0
            .borrow_mut()
            .begin(d, q.get_timestamp_period(), 1, choice)
    }
    pub(crate) fn reject(&self, decision: Decision, index: usize) {
        self.0.borrow_mut().reject(decision, index)
    }
    pub(crate) fn defer(&self, decision: Decision) {
        self.0.borrow_mut().defer(decision)
    }
    pub(crate) fn feedback(&self) -> Vec<Feedback> {
        self.0.borrow().feedback()
    }
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(super) fn test_cache(&self, cache: Option<super::xrs_profile::Cache>) {
        self.0.borrow_mut().test_cache(cache)
    }
}

impl crate::viewport_gpu_timing::profile::Pair {
    // Standalone encoders have no renderer scope. Retain local timestamp
    // measurement for them, including the isolated renderer benchmarks.
    pub(crate) fn managed(
        &mut self,
        device: &wgpu::Device,
        period: f32,
        family: Family<usize>,
        size: [u32; 2],
        work: impl Hash,
        counts: [usize; 2],
    ) -> (usize, Option<Probe>, Option<[u64; 2]>) {
        if let Some(selection) = family.measure(size, work, [counts[0], counts[1], 0]) {
            return (
                selection.value,
                selection.probe,
                selection.medians.map(|v| [v[0], v[1]]),
            );
        }
        self.choose(device, period, counts)
    }
}

/// One standalone queue comparison uses the same checks as a frame family.
/// There is no local kernel objective: the interval includes the join.
pub(crate) struct QueueTrial(race::Race);
impl QueueTrial {
    pub fn new() -> Self {
        Self(race::Race::new(3, 0))
    }
    pub fn winner(&self) -> bool {
        self.0.incumbent == 1
    }
    pub fn next(&mut self) -> Option<bool> {
        self.0.next().map(|i| i == 1)
    }
    pub fn settled(&self) -> bool {
        self.0.settled() && self.0.baseline.is_some()
    }
    pub fn complete(&mut self, elapsed: Option<u64>) {
        if let Some(ns) = elapsed {
            self.0.accept(race::Sample {
                kernel: ns,
                frame: ns,
                shape: 0,
            });
        } else {
            self.0.invalid_sample();
        }
    }
}
