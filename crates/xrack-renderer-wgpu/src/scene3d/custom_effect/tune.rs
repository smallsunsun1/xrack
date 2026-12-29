//! A workload owns exactly one outstanding ticket. Calibration shares the
//! renderer's timestamp pairs; recording a fallback never completes a trial.
use super::race::{Outcome, Race, Sample};
use super::*;
use crate::scene3d::xrs_profile::Cache;
use crate::viewport_gpu_timing::profile::{FrameSample, Meter, Probe};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc,
};

type Key = u64;
fn signature(input: impl Hash) -> Key {
    let mut h = DefaultHasher::new();
    input.hash(&mut h);
    h.finish()
}
struct Waiting {
    ticket: u64,
    frame: Option<mpsc::Receiver<Option<FrameSample>>>,
}
struct Entry {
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
        let outcome = self.race.accept(Sample {
            kernel,
            frame,
            shape,
        });
        let label = match outcome {
            Outcome::FrameVeto => "whole-frame veto",
            Outcome::Drift => "workload drift",
            Outcome::Backoff => "invalid timestamps",
            Outcome::Changed | Outcome::Held => self.labels[self.race.incumbent],
            _ => return,
        };
        crate::feature_profile::decision("effect feedback", label);
        if matches!(
            outcome,
            Outcome::Changed | Outcome::Held | Outcome::FrameVeto
        ) && self.race.settled()
            && let Some(value) = self.race.baseline
            && value.frame != 0
            && let Some(cache) = cache
        {
            cache.store(
                self.key,
                [
                    self.race.incumbent as u64,
                    value.kernel,
                    value.shape,
                    value.frame,
                ],
            );
        }
    }
}

pub(super) struct Trials {
    #[cfg(test)]
    pub(super) reference: Option<([u32; 2], crate::viewport_gpu_timing::profile::Pair)>,
    entries: VecDeque<Entry>,
    pub(super) enabled: bool,
    opened: bool,
    cache: Option<Cache>,
    ready: bool,
    queue: VecDeque<Key>,
    active: Option<Key>,
    managed: bool,
}

impl Default for Trials {
    fn default() -> Self {
        Self {
            #[cfg(test)]
            reference: None,
            entries: VecDeque::new(),
            enabled: crate::rdg::adaptive(),
            opened: false,
            cache: None,
            ready: false,
            queue: VecDeque::new(),
            active: None,
            managed: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Decision {
    key: Option<Key>,
    pub order: [usize; 3],
    pub incumbent: usize,
    sample: bool,
}
impl Decision {
    fn new(key: Option<Key>, incumbent: usize, test: Option<usize>) -> Self {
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
            incumbent,
            sample: test.is_some(),
        }
    }
}
fn usable(device: &wgpu::Device, size: [u32; 2], program: &CompiledRun) -> bool {
    let Some([x, y]) = program.group else {
        return true;
    };
    let l = device.limits();
    x <= l.max_compute_workgroup_size_x
        && y <= l.max_compute_workgroup_size_y
        && x.checked_mul(y)
            .is_some_and(|n| n <= l.max_compute_invocations_per_workgroup)
        && program.shared <= l.max_compute_workgroup_storage_size
        && size[0].div_ceil(x) <= l.max_compute_workgroups_per_dimension
        && size[1].div_ceil(y) <= l.max_compute_workgroups_per_dimension
        && HDR_FORMAT
            .guaranteed_format_features(device.features())
            .allowed_usages
            .contains(wgpu::TextureUsages::STORAGE_BINDING)
}

impl Trials {
    // Reproduce the previous two-way policy in paired benchmark runs only.
    #[cfg(test)]
    pub(super) fn original(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        size: [u32; 2],
        run: &CompiledRun,
    ) -> (Decision, Option<Probe>) {
        let Some(tile) = run.alternate.as_deref() else {
            return (Decision::new(None, 0, None), None);
        };
        let initial = prefer_compute(d, size, tile);
        let fixed = Decision::new(None, usize::from(initial), None);
        if !self.enabled
            || !d.features().contains(wgpu::Features::TIMESTAMP_QUERY)
            || tile.shared > d.limits().max_compute_workgroup_storage_size
            || (initial
                && tile.replay >= 16
                && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Profile)
        {
            return (fixed, None);
        }
        let Some((old, pair)) = &mut self.reference else {
            return (fixed, None);
        };
        if *old != size {
            *old = size;
            *pair = Default::default();
        }
        let (idx, probe, _) = pair.choose(d, q.get_timestamp_period(), [1, 1]);
        (Decision::new(None, usize::from(initial) ^ idx, None), probe)
    }

    pub(super) fn open(&mut self, d: &wgpu::Device) {
        if self.opened || !self.enabled {
            return;
        }
        self.opened = true;
        let signature = (
            "scene-aware-v3",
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
        if self.managed && !self.queue.contains(&key) && self.queue.len() < 16 {
            self.queue.push_back(key)
        }
    }

    pub(super) fn choose(
        &mut self,
        d: &wgpu::Device,
        size: [u32; 2],
        run: &CompiledRun,
        owner: Option<Owner<'_>>,
        input: wgpu::TextureFormat,
        warming: [bool; 3],
    ) -> Decision {
        let variants = run.variants();
        let mut eligible = 0u8;
        for (i, program) in variants.iter().enumerate() {
            if program.is_some_and(|v| usable(d, size, v)) {
                eligible |= 1 << i;
            }
        }
        let tile = run.alternate.as_deref();
        let preferred = if eligible & 2 != 0 && tile.is_some_and(|v| prefer_compute(d, size, v)) {
            1
        } else if eligible & 1 != 0 {
            0
        } else if eligible & 4 != 0 {
            2
        } else {
            0
        };
        let fixed = Decision::new(None, preferred, None);
        if !self.enabled
            || eligible.count_ones() < 2
            || !d.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return fixed;
        }
        if preferred == 1
            && tile.is_some_and(|v| v.replay >= 16)
            && crate::RenderOptimizer::configured() != crate::RenderOptimizer::Profile
        {
            eligible &= !1;
        }
        if eligible.count_ones() < 2 {
            return fixed;
        }
        self.open(d);
        if !self.ready {
            self.ready = self.cache.as_mut().is_none_or(Cache::ready);
            if !self.ready {
                return fixed;
            }
        }
        let key = signature((
            variants.map(|v| v.map(|p| (p.fingerprint, p.group, p.shared))),
            eligible,
            size,
            input,
            run.first,
            run.count,
            owner.map(|v| (v.path, v.id, v.capture)),
        ));
        let position = self.entries.iter().position(|v| v.key == key);
        let mut entry = if let Some(e) = position.and_then(|i| self.entries.remove(i)) {
            e
        } else {
            let mut race = Race::new(eligible, preferred);
            let restored = self.cache.as_ref().and_then(|c| c.lookup(key)).is_some_and(
                |[choice, kernel, shape, frame]| {
                    frame > 0
                        && choice < 3
                        && race.restore(
                            choice as usize,
                            Sample {
                                kernel,
                                shape,
                                frame,
                            },
                        )
                },
            );
            if restored {
                crate::feature_profile::decision("effect feedback", "restored device profile");
            }
            Entry {
                key,
                size,
                labels: [
                    if run.group.is_some() {
                        "compute"
                    } else {
                        "raster"
                    },
                    "compute",
                    "compact",
                ],
                race,
                restored,
                deferred: 0,
                warming: false,
                meter: Meter::default(),
                serial: 0,
                waiting: None,
                requested: None,
            }
        };
        entry.poll(d, &mut self.cache);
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
        let result = Decision::new(Some(key), entry.race.incumbent, trial);
        if self.entries.len() >= 16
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
        q: &wgpu::Queue,
        choice: Decision,
    ) -> Option<Probe> {
        if !choice.sample {
            return None;
        }
        let key = choice.key?;
        if self.managed && self.active.take() != Some(key) {
            return None;
        }
        let entry = self.entries.front_mut().filter(|e| e.key == key)?;
        entry.requested = None;
        entry.serial = entry.serial.wrapping_add(1);
        let Some(probe) = entry
            .meter
            .begin(d, q.get_timestamp_period(), entry.serial, 1)
        else {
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
            frame,
        });
        // Reserve the next calibration turn at the back of the queue. If
        // the ticket has not retired yet, choose() will not issue another.
        if !entry.race.settled() {
            self.enqueue(key);
        }
        Some(probe)
    }
    pub(super) fn reject(&mut self, decision: Decision, index: usize) {
        if let Some(entry) = self
            .entries
            .front_mut()
            .filter(|e| Some(e.key) == decision.key)
        {
            entry.race.reject(index);
            entry.waiting = None;
            entry.requested = None;
        }
    }
    pub(super) fn defer(&mut self, decision: Decision) {
        if decision.sample
            && let Some(key) = decision.key
        {
            self.enqueue(key);
        }
    }
}

impl crate::scene3d::SceneRenderer {
    pub(crate) fn preload_effect_profile(&mut self, device: &wgpu::Device) {
        if std::env::var_os("XRACK_XRG_PROFILE_CACHE").is_some()
            && device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            self.postprocess.effects.trials.open(device);
        }
    }
}

impl crate::Renderer {
    pub(crate) fn begin_effect_feedback(&mut self, reserved: bool) {
        let trials = &mut self.scene3d.postprocess.effects.trials;
        trials.managed = true;
        trials.active = if reserved {
            None
        } else {
            trials.queue.pop_front()
        };
        if trials.enabled
            && trials.active.is_some()
            && self
                .device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            self.viewport_gpu_timing.measure_effects();
        }
    }
    /// Last measured incumbent for each recently used offline kernel family.
    pub fn effect_feedback(&self) -> Vec<crate::rdg::EffectFeedback> {
        self.scene3d
            .postprocess
            .effects
            .trials
            .entries
            .iter()
            .map(|e| {
                let base = e.race.baseline;
                crate::rdg::EffectFeedback {
                    workload: e.key,
                    size: e.size,
                    program: e.labels[e.race.incumbent],
                    kernel_ns: base.map(|x| x.kernel),
                    frame_ns: base.map(|x| x.frame).filter(|&v| v > 0),
                    restored: e.restored,
                    settled: e.race.settled() && base.is_some(),
                    warming: e.warming,
                    deferred: e.deferred,
                    switches: e.race.changes,
                    vetoes: e.race.vetoes,
                    retests: e.race.retests,
                    accepted: e.race.valid,
                    rejected: e.race.invalid,
                }
            })
            .collect()
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a timestamp-capable GPU and XRACK_TEST_FEEDBACK_PACKAGE"]
fn render_feature_feedback_without_inspector_and_reopen() -> Result<(), Box<dyn std::error::Error>>
{
    use xrack_runtime::{Color, Length, Node, Value};
    let Some(file) = std::env::var_os("XRACK_TEST_FEEDBACK_PACKAGE") else {
        return Ok(());
    };
    if !crate::rdg::adaptive() {
        return Ok(());
    }
    let package = std::fs::read_to_string(file)?;
    let feature = crate::RenderFeature::from_compiled_effects(
        &package,
        &[[1.13, 0., 0.], [1., 0., 0.], [0., 1., 0.], [0.9, 1.1, 0.7]],
    )?;
    let _reg = crate::register_render_feature("test/feedback", feature.clone())?;
    let dir = tempfile::tempdir()?;
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut window = Node::new("Window", None);
    let mut view = Node::new("SceneView3D", Some("feedback"));
    view.set_property("width", Length(320.).into());
    view.set_property("height", Length(192.).into());
    view.set_property("scene-background", Value::Color(Color(0xe08040ff)));
    view.set_property("cache-rendering", Value::Bool(false));
    view.set_property(
        "render-extensions",
        Value::StringList(vec!["test/feedback".into()]),
    );
    window.children.push(view);
    let mut chosen = None;
    for restored in [false, true] {
        let mut renderer = crate::Renderer::with_device(gpu.clone())?;
        if !restored {
            let mut first = Cache::session(&renderer.device, ("session-test", 23));
            first.store(12u32, [1, 500, 22, 600]);
            let second = Cache::session(&renderer.device, ("session-test", 23));
            assert_eq!(second.lookup(12u32), Some([1, 500, 22, 600]));
            assert_eq!(
                Cache::session(&renderer.device, ("session-test", 24)).lookup(12u32),
                None
            );
        }
        if !renderer
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return Ok(());
        }
        let state = &mut renderer.scene3d.postprocess.effects.trials;
        state.opened = true;
        state.cache = Cache::open(
            dir.path().into(),
            &renderer.device,
            "feedback-test",
            true,
            "v1",
        );
        crate::scene3d::xrs_profile::drain();
        renderer.prewarm_render_feature(&feature)?;
        let start = std::time::Instant::now();
        while renderer.poll_render_features() > 0 {
            assert!(start.elapsed().as_secs() < 45);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut ready = false;
        for _ in 0..120 {
            renderer.snapshot(&window, 320, 192, 1., &Default::default())?;
            let state = renderer.effect_feedback();
            if let Some(e) = state.first()
                && e.settled
                && e.frame_ns.is_some()
            {
                println!("GPU feedback {e:?}");
                assert_eq!(e.restored, restored);
                assert!(e.kernel_ns.is_some_and(|k| k > 0));
                if restored {
                    assert_eq!(chosen, Some(e.program));
                } else {
                    assert!(e.accepted >= 14);
                    chosen = Some(e.program);
                }
                ready = true;
                break;
            }
        }
        assert!(ready, "feedback stalled: {:?}", renderer.effect_feedback());
        crate::scene3d::xrs_profile::drain();
        if restored {
            window.children[0].set_property("width", Length(312.).into());
            renderer.snapshot(&window, 320, 192, 1., &Default::default())?;
            let observations = renderer.effect_feedback();
            assert!(observations.iter().any(|e| e.size[0] == 312 && !e.restored));
            let (_, mut report) = crate::rdg::capture(|| ());
            report.attach_feedback(&renderer);
            assert!(report.html().contains("GPU specialization"));
            assert!(
                report.json()["feedback"]
                    .as_array()
                    .is_some_and(|a| a.len() >= 2)
            );
        }
    }
    Ok(())
}
