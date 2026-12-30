//! Scheduling and asynchronous readback shared by all specialization domains.
use super::{
    Request,
    race::{Outcome, Race, Sample},
};
use crate::scene3d::xrs_profile::Cache;
use crate::viewport_gpu_timing::profile::{FrameSample, Meter, Probe};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc,
};
type Key = u64;
pub(super) fn signature(input: impl Hash) -> Key {
    let mut h = DefaultHasher::new();
    input.hash(&mut h);
    h.finish()
}
struct Waiting {
    age: u8,
    ticket: u64,
    frame: Option<mpsc::Receiver<Option<FrameSample>>>,
    #[cfg(xrg_live)]
    graph: Option<(mpsc::Receiver<Option<u64>>, super::FrameCheck)>,
}
impl Waiting {
    fn receive(&self) -> Result<Option<FrameSample>, mpsc::TryRecvError> {
        #[cfg(xrg_live)]
        if let Some((rx, valid)) = &self.graph {
            if !valid.get() {
                return Ok(None);
            }
            return rx.try_recv().map(|v| v.map(|ns| (0, ns)));
        }
        self.frame
            .as_ref()
            .ok_or(mpsc::TryRecvError::Disconnected)?
            .try_recv()
    }
}
struct Entry {
    stable: Option<Decision>,
    family: &'static str,
    whole: bool,
    key: Key,
    size: [u32; 2],
    labels: [&'static str; 3],
    race: Race,
    meter: Meter,
    serial: u64,
    waiting: Option<Waiting>,
    requested: Option<usize>,
    restored: bool,
    warming: bool,
    deferred: u32,
}
impl Entry {
    fn poll(&mut self, device: &wgpu::Device, cache: &mut Option<Cache>) {
        if self.whole {
            let Some(w) = &mut self.waiting else { return };
            let received = match w.receive() {
                Ok(v) => Some(v),
                Err(mpsc::TryRecvError::Empty) if w.age < 120 => {
                    w.age += 1;
                    None
                }
                _ => Some(None),
            };
            let Some(value) = received else { return };
            self.waiting = None;
            if let Some((shape, frame)) = value {
                self.accept(frame, frame, shape, cache);
            } else {
                self.race.invalid_sample();
            }
            return;
        }
        let mut result = None;
        self.meter.poll(device, |ticket, time| {
            if self.waiting.as_ref().is_some_and(|w| w.ticket == ticket) {
                result = Some(time);
            }
        });
        let Some(kernel) = result else { return };
        let Some(wait) = self.waiting.take() else {
            return;
        };
        let scene = match wait.frame {
            Some(rx) => rx.try_recv().ok().flatten(),
            None => Some((0, 0)),
        };
        let (Some(kernel), Some((shape, frame))) = (kernel, scene) else {
            self.race.invalid_sample();
            return;
        };
        self.accept(kernel, frame, shape, cache);
    }
    fn accept(&mut self, kernel: u64, frame: u64, shape: u64, cache: &mut Option<Cache>) {
        let sample = Sample {
            kernel,
            frame,
            shape,
        };
        let outcome = if self.whole {
            self.race.accept_frame(sample)
        } else {
            self.race.accept(sample)
        };
        let label = match outcome {
            Outcome::FrameVeto => "whole-frame veto",
            Outcome::Drift => "workload drift",
            Outcome::Backoff => "invalid timestamps",
            Outcome::Changed | Outcome::Held => self.labels[self.race.incumbent],
            _ => return,
        };
        crate::feature_profile::decision(self.family, label);
        crate::rdg::event(|| {
            serde_json::json!({"type":"decision","family":self.family,"outcome":format!("{outcome:?}"),"winner":self.labels[self.race.incumbent],
            "medians_ns":self.race.recorded(),"candidates":self.labels,"label":label})
        });
        if matches!(
            outcome,
            Outcome::Changed | Outcome::Held | Outcome::FrameVeto
        ) && self.race.settled()
            && let Some(value) = self.race.baseline
            && value.frame != 0
            && let Some(cache) = cache
        {
            cache.store_race(
                self.key,
                [
                    self.race.incumbent as u64,
                    value.kernel,
                    value.shape,
                    value.frame,
                ],
                self.race.recorded(),
            );
        }
    }
}

pub(super) struct Controller {
    #[cfg(test)]
    pub(super) previous: bool,
    #[cfg(test)]
    pub(super) reuse_hits: u32,
    #[cfg(test)]
    pub(super) trials: u32,
    #[cfg(xrg_live)]
    pub(super) composition: super::joint::Composition,
    #[cfg(all(test, xrg_live))]
    pub(super) independent: bool,
    // Move a pointer on each cache hit, keeping the sample history and
    // readback buffers in place even with many concurrent families.
    entries: VecDeque<Box<Entry>>,
    pub(super) enabled: bool,
    opened: bool,
    cache: Option<Cache>,
    ready: bool,
    queue: VecDeque<Key>,
    active: Option<Key>,
    primed: Option<Key>,
    managed: bool,
}

impl Default for Controller {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            #[cfg(test)]
            previous: false,
            #[cfg(test)]
            reuse_hits: 0,
            #[cfg(test)]
            trials: 0,
            #[cfg(xrg_live)]
            composition: Default::default(),
            enabled: crate::rdg::adaptive(),
            #[cfg(all(test, xrg_live))]
            independent: false,
            opened: false,
            cache: None,
            ready: false,
            queue: VecDeque::new(),
            active: None,
            primed: None,
            managed: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Decision {
    #[cfg(xrg_live)]
    pub(super) member: Option<super::joint::Member>,
    key: Option<Key>,
    pub order: [usize; 3],
    pub incumbent: usize,
    pub(super) sample: bool,
    #[cfg(xrg_bindings)]
    pub(super) settled: bool,
    pub(super) medians: Option<[u64; 3]>,
}
impl Decision {
    pub(crate) fn new(key: Option<Key>, incumbent: usize, test: Option<usize>) -> Self {
        let mut order = [0, 1, 2];
        order.swap(0, incumbent);
        if let Some(candidate) = test
            && candidate != incumbent
        {
            if order[2] == candidate {
                order.swap(1, 2);
            }
            order.swap(0, 1);
        }
        Self {
            key,
            order,
            #[cfg(xrg_live)]
            member: None,
            incumbent,
            sample: test.is_some(),
            #[cfg(xrg_bindings)]
            settled: false,
            medians: None,
        }
    }
}

impl Controller {
    #[cfg(xrg_live)]
    pub(super) fn idle(&self) -> bool {
        self.active.is_none()
    }
    pub(super) fn start_frame(&mut self, reserved: bool) -> bool {
        #[cfg(test)]
        {
            self.trials = 0;
        }
        #[cfg(xrg_live)]
        self.composition.begin();
        self.managed = true;
        self.active = if reserved {
            None
        } else {
            self.queue.pop_front()
        };
        self.enabled && self.active.is_some()
    }
    pub(super) fn open(&mut self, d: &wgpu::Device) {
        if self.opened || !self.enabled {
            return;
        }
        self.opened = true;
        let signature = (
            "scene-aware-v5",
            include_str!("../occlusion.wgsl"),
            include_str!("../shadow/fit.wgsl"),
            include_str!("../bloom.wgsl"),
            include_str!("../screen_indirect.wgsl"),
            include_str!("../world/compact.wgsl"),
            include_str!("../world/meshlet.wgsl"),
            std::env::var("XRACK_XRG_PROFILE_TAG").unwrap_or_default(),
        );
        self.cache = Some(
            std::env::var_os("XRACK_XRG_PROFILE_CACHE")
                .and_then(|dir| Cache::open(dir.into(), d, "offline", true, &signature))
                .unwrap_or_else(|| Cache::session(d, &signature)),
        );
        self.ready = false;
    }

    fn enqueue(&mut self, key: Key) {
        if self.managed && !self.queue.contains(&key) && self.queue.len() < 64 {
            self.queue.push_back(key)
        }
    }

    #[cfg(xrg_live)]
    pub(super) fn cached(&mut self, d: &wgpu::Device, request: Request) -> Option<usize> {
        self.open(d);
        let cache = self.cache.as_mut()?;
        if !cache.ready() {
            return None;
        }
        let [i, kernel, shape, frame] = cache.lookup(request.key)?;
        let sample = Sample {
            kernel,
            shape,
            frame,
        };
        (i < 3 && request.eligible & (1 << i) != 0 && frame > 0 && sample.valid())
            .then_some(i as usize)
    }
    pub(super) fn choose(&mut self, d: &wgpu::Device, request: Request) -> Decision {
        let Request {
            key,
            eligible,
            preferred,
            labels,
            whole,
            family,
            size,
            warming,
        } = request;
        let fixed = Decision::new(None, preferred, None);
        if !self.enabled
            || eligible.count_ones() < 2
            || !d.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return fixed;
        }
        self.open(d);
        if !self.ready {
            self.ready = self.cache.as_mut().is_none_or(Cache::ready);
            if !self.ready {
                return fixed;
            }
        }
        // Identical local kernels in views with and without e.g. AO have
        // different frame baselines. Never let one overwrite the other's
        // measured runner-up or invalidate its shape on the next launch.
        #[cfg(xrg_live)]
        let key = match (whole, self.composition.view) {
            (false, Some(view)) => signature((key, view)),
            _ => key,
        };
        let position = self.entries.iter().position(|v| v.key == key);
        let mut entry = if let Some(e) = position.and_then(|i| self.entries.remove(i)) {
            e
        } else {
            let mut race = Race::new(eligible, preferred);
            let restored = self
                .cache
                .as_ref()
                .and_then(|c| c.lookup_race(key))
                .is_some_and(|([choice, kernel, shape, frame], medians)| {
                    frame > 0
                        && choice < 3
                        && race.restore_profile(
                            choice as usize,
                            Sample {
                                kernel,
                                shape,
                                frame,
                            },
                            medians,
                        )
                });
            if restored {
                crate::feature_profile::decision(family, "restored device profile");
            }
            Box::new(Entry {
                stable: None,
                key,
                size,
                labels,
                family,
                whole,
                race,
                restored,
                deferred: 0,
                warming: false,
                meter: Meter::default(),
                serial: 0,
                waiting: None,
                requested: None,
            })
        };
        #[cfg(test)]
        if self.previous {
            entry.stable = None;
        }
        if let Some(decision) = entry.stable.take()
            && entry.race.reuse()
        {
            #[cfg(test)]
            {
                self.reuse_hits += 1;
            }
            entry.stable = Some(decision);
            self.entries.push_front(entry);
            return decision;
        }
        entry.race.measured = None;
        if entry.waiting.is_some() {
            entry.poll(d, &mut self.cache);
        }
        if entry.waiting.is_none() && entry.requested.is_none() {
            entry.requested = entry.race.next();
        }
        let mut trial = entry.requested;
        entry.warming = trial.is_some_and(|index| warming[index]);
        if entry.warming {
            // Do not instrument the entire frame while a pipeline is pending.
            entry.deferred = entry.deferred.saturating_add(1);
            trial = None;
        } else if trial.is_some() && self.managed && self.active != Some(key) {
            self.enqueue(key);
            trial = None;
        }
        let mut result = Decision::new(Some(key), entry.race.incumbent, trial);
        #[cfg(xrg_bindings)]
        {
            result.settled = entry.race.settled() && entry.race.baseline.is_some();
            #[cfg(xrg_live)]
            if result.settled && !entry.whole {
                result.member = entry.race.runner_up().map(|next| super::joint::Member {
                    key,
                    winner: entry.race.incumbent,
                    next,
                });
            }
        }
        // The medians notification belongs only to the draw that committed
        // a comparison. Replaying it would double-count geometry decisions.
        if entry.waiting.is_none()
            && entry.requested.is_none()
            && entry.race.settled()
            && entry.race.baseline.is_some()
        {
            entry.stable = Some(result);
        }
        result.medians = entry.race.measured;
        if self.entries.len() >= 64
            && let Some(old) = self.entries.pop_back()
        {
            self.queue.retain(|&v| v != old.key);
        }
        self.entries.push_front(entry);
        result
    }

    pub(super) fn begin(
        &mut self,
        d: &wgpu::Device,
        period: f32,
        count: usize,
        choice: Decision,
    ) -> Option<Probe> {
        if !choice.sample || count == 0 {
            return None;
        }
        let key = choice.key?;
        if self.managed && self.active.take() != Some(key) {
            return None;
        }
        self.primed = None;
        let entry = self.entries.front_mut().filter(|e| e.key == key)?;
        entry.requested = None;
        entry.serial = entry.serial.wrapping_add(1);
        #[cfg(test)]
        {
            self.trials += 1;
        }
        if entry.whole {
            if let Some(frame) = crate::viewport_gpu_timing::profile::watch_whole_frame() {
                entry.waiting = Some(Waiting {
                    ticket: entry.serial,
                    frame: Some(frame),
                    #[cfg(xrg_live)]
                    graph: None,
                    age: 0,
                });
                if !entry.race.settled() {
                    self.enqueue(key);
                }
            } else {
                entry.race.invalid_sample();
            }
            return None;
        }
        let Some(probe) = entry.meter.begin(d, period, entry.serial, count) else {
            entry.race.invalid_sample();
            return None;
        };
        let frame = probe.watch_frame();
        if self.managed && frame.is_none() {
            entry.race.invalid_sample();
            return None;
        }
        entry.waiting = Some(Waiting {
            ticket: entry.serial,
            age: 0,
            frame,
            #[cfg(xrg_live)]
            graph: None,
        });
        // Reserve the next calibration turn at the back of the queue. If
        // the ticket has not retired yet, choose() will not issue another.
        if !entry.race.settled() {
            self.enqueue(key);
        }
        Some(probe)
    }
    #[cfg(xrg_live)]
    pub(super) fn graph_probe(
        &mut self,
        decision: Decision,
        valid: super::FrameCheck,
    ) -> Option<mpsc::SyncSender<Option<u64>>> {
        let key = decision.key?;
        if !decision.sample || self.active != Some(key) {
            return None;
        }
        let entry = self
            .entries
            .front_mut()
            .filter(|e| e.key == key && e.whole)?;
        self.active = None;
        #[cfg(test)]
        {
            self.trials += 1;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        entry.requested = None;
        entry.waiting = Some(Waiting {
            ticket: 0,
            age: 0,
            frame: None,
            graph: Some((rx, valid)),
        });
        if !entry.race.settled() {
            self.enqueue(key);
        }
        Some(tx)
    }
    pub(super) fn reject(&mut self, decision: Decision, index: usize) {
        if let Some(entry) = self
            .entries
            .front_mut()
            .filter(|e| Some(e.key) == decision.key)
        {
            entry.race.reject(index);
            entry.stable = None;
            entry.waiting = None;
            entry.requested = None;
        }
    }
    // A history-based challenger (incremental AO) needs two consecutive
    // turns when the incumbent overwrites its input history. Grant one
    // immediate retry, then rotate even if the camera never stabilizes.
    pub(super) fn prime_history(&mut self, decision: Decision) {
        let Some(key) = decision.key else { return };
        if !decision.sample || self.active != Some(key) {
            return;
        }
        self.active = None;
        let retry = self.primed.take() == Some(key);
        if let Some(entry) = self.entries.front_mut().filter(|e| e.key == key) {
            entry.deferred = entry.deferred.saturating_add(1);
            // A continuously changing projection may never build reusable
            // history. Back off instead of timing every frame indefinitely.
            if retry {
                // The missing second arm may rewind a half-pair. Ask
                // the race for its next arm again before issuing a ticket.
                entry.requested = None;
                if entry.race.invalid_sample() == Outcome::Backoff {
                    return;
                }
            }
        }
        if retry {
            self.enqueue(key);
        } else {
            self.primed = Some(key);
            self.queue.push_front(key);
        }
    }
    pub(super) fn defer(&mut self, decision: Decision) {
        if decision.sample
            && let Some(key) = decision.key
        {
            if let Some(entry) = self.entries.front_mut().filter(|e| e.key == key) {
                entry.deferred = entry.deferred.saturating_add(1);
                entry.warming = true;
            }
            self.enqueue(key);
        }
    }
}

#[test]
fn specialization_history_retries_once_then_yields_to_other_families() {
    let mut service = Controller::default();
    service.start_frame(false);
    service.enqueue(17);
    service.enqueue(23);
    let warm = Decision::new(Some(17), 1, Some(0));
    let mut race = Race::new(3, 1);
    for _ in 0..3 {
        assert_eq!(
            race.accept(Sample {
                kernel: 125,
                frame: 500,
                shape: 7
            }),
            Outcome::Sampling
        );
    }
    service.entries.push_front(Box::new(Entry {
        key: 17,
        family: "history",
        whole: false,
        size: [64, 64],
        labels: ["incremental", "full", ""],
        requested: race.next(),
        race,
        meter: Meter::default(),
        serial: 0,
        waiting: None,
        stable: None,
        restored: false,
        warming: false,
        deferred: 0,
    }));
    service.start_frame(false);
    service.prime_history(warm);
    assert_eq!(service.active, None);
    assert_eq!(service.entries[0].requested, Some(0));
    service.start_frame(true);
    assert_eq!(service.active, None);
    service.start_frame(false);
    assert_eq!(service.active, Some(17));
    service.prime_history(warm);
    assert!(service.entries[0].requested.is_none());
    assert_eq!(service.entries[0].race.next(), Some(1));
    service.start_frame(false);
    assert_eq!(service.active, Some(23));
    service.start_frame(false);
    assert_eq!(service.active, Some(17));
}

impl Controller {
    #[cfg(test)]
    pub(super) fn test_cache(&mut self, cache: Option<Cache>) {
        self.opened = true;
        self.cache = cache;
        self.ready = false;
    }
    pub(super) fn feedback(&self) -> Vec<super::Feedback> {
        self.entries
            .iter()
            .map(|e| {
                let base = e.race.baseline;
                super::Feedback {
                    family: e.family,
                    workload: e.key,
                    size: e.size,
                    program: e.labels[e.race.incumbent],
                    kernel_ns: base.filter(|_| !e.whole).map(|x| x.kernel),
                    frame_ns: base.map(|x| x.frame).filter(|&v| v > 0),
                    restored: e.restored,
                    settled: e.race.settled() && base.is_some(),
                    warming: e.warming,
                    deferred: e.deferred,
                    switches: e.race.changes,
                    vetoes: e.race.vetoes,
                    retests: e.race.retests,
                    accepted: e.race.valid,
                    avoided: e.race.saved,
                    rejected: e.race.invalid,
                }
            })
            .collect()
    }
}
