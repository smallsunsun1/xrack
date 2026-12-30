//! Diagnostics and tuning for full, submitted offscreen/window frames.
use std::{sync::OnceLock, time::Instant};

pub(crate) struct Stages(Option<Instant>);
impl Stages {
    pub fn start() -> Self {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        Self(
            (*ENABLED.get_or_init(|| std::env::var_os("XRACK_XRG_STAGES").is_some()))
                .then(Instant::now),
        )
    }
    pub fn mark(&mut self, name: &str) {
        if let Some(prior) = self.0.as_mut() {
            let end = Instant::now();
            eprintln!("record,{name},{}", end.duration_since(*prior).as_nanos());
            *prior = Instant::now();
        }
    }
    pub fn pipelines(&self, n: usize) {
        if self.0.is_some() {
            eprintln!("pipelines,{n}");
        }
    }
    pub fn enabled(&self) -> bool {
        self.0.is_some()
    }
}

use super::render_world::Plan;
use super::xrs_profile::Cache;
use crate::specialization::timing::{Candidate, Decision, Selector};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Strategy {
    Original,
    Receiver,
    Joint,
}

impl Candidate for Strategy {
    const ALL: [Self; 3] = [Self::Original, Self::Receiver, Self::Joint];
    fn index(self) -> usize {
        self as usize
    }
}
impl Strategy {
    fn challengers(features: u8) -> (Self, Option<Self>) {
        // Compare scheduling first when the receiver is specialized. That
        // trial reuses the current material pipelines. Keep the generic
        // receiver in the search for a second, independent comparison.
        if features == 3 {
            (Self::Receiver, Some(Self::Original))
        } else {
            (Self::Original, None)
        }
    }
    fn named(self) -> (&'static str, Self) {
        (
            match self {
                Self::Joint => "joint",
                Self::Receiver => "receiver",
                Self::Original => "original",
            },
            self,
        )
    }

    fn apply(self, mut plan: Plan) -> Plan {
        if self != Self::Joint {
            plan.ao_first = false;
            plan.geometry_first = false;
        }
        if self == Self::Original {
            plan.receiver_taps = 0;
            plan.single_shadow = false;
        }
        plan
    }
}
struct Pending {
    ticket: u64,
    ns: mpsc::Receiver<Option<u64>>,
    age: u8,
}

#[derive(Default)]
struct Signature {
    digest: DefaultHasher,
    views: u32,
    receiver: bool,
    reorder: bool,
}
impl Signature {
    fn choices(&self) -> u8 {
        u8::from(self.receiver) | (u8::from(self.reorder) << 1)
    }
    fn add(&mut self, plan: Plan, shape: impl Hash) {
        self.views += 1;
        self.receiver |= plan.receiver_taps != 0;
        self.reorder |= plan.ao_first || plan.geometry_first;
        (
            shape,
            plan.tasks,
            plan.ao_first,
            plan.geometry_first,
            plan.receiver_taps,
            plan.single_shadow,
        )
            .hash(&mut self.digest);
    }
    fn key(&self) -> Option<u64> {
        // Avoid redundant candidates when the graph has no possible rewrite.
        (self.views > 0 && self.receiver && self.reorder).then(|| self.digest.finish())
    }
}

pub(crate) struct Controller {
    tune: bool,
    replay: bool,
    shared: bool,
    forward: u8,
    namespace: u64,
    size: [u32; 2],
    validation: Option<(u64, crate::specialization::FrameCheck)>,
    measurement: Option<mpsc::Receiver<Option<u64>>>,
    trace: bool,
    cache: Option<Cache>,
    selector: Selector<u64, Strategy>,
    previous: Option<u64>,
    pending: Option<Pending>,
    current: Option<(u64, Decision<Strategy>)>,
    shape: Signature,
    choice: Strategy,
    pub(crate) budget: Option<u64>,
    pub(crate) frames: u64,
}
impl Controller {
    #[cfg(test)]
    pub(super) fn independent(&mut self) {
        self.shared = false;
    }
    pub fn new(device: &wgpu::Device) -> Option<Box<Self>> {
        let variable = crate::optimization::setting("XRACK_XRG_VIEW");
        // A queue callback also measures host stalls, driver and compositor
        // latency. Only a GPU interval is evidence for a program change.
        let measurable =
            crate::rdg::adaptive() && device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let tune = measurable && variable.as_deref() == Ok("tune");
        let replay = measurable && variable.as_deref() == Ok("auto");
        let active = tune || replay;
        let budget = std::env::var("XRACK_XRG_FRAME_BUDGET")
            .ok()
            .and_then(|v| v.parse().ok());
        if !active && budget.is_none() {
            return None;
        }
        let shared = active;
        // An explicit view override requests replay only. The automatic
        // policy can also complete an incomplete or invalidated profile.
        let tune = tune || (shared && replay && std::env::var_os("XRACK_XRG_VIEW").is_none());
        let signature = (
            (
                "forward-ui-xrg-v11",
                (
                    std::env::var("XRACK_LIGHT_FALLOFF").unwrap_or_default(),
                    std::env::var("XRACK_LIGHT_TAIL").unwrap_or_default(),
                    std::env::var("XRACK_LIGHT_PAIR").unwrap_or_default(),
                    std::env::var("XRACK_VIEW_IMAGE").unwrap_or_default(),
                    std::env::var("XRACK_UI_BIND_CACHE").unwrap_or_default(),
                    std::env::var("XRACK_WINDOW_RESOLVE").unwrap_or_default(),
                    std::env::var("XRACK_LAYER_SCHEDULE").unwrap_or_default(),
                ),
                std::env::var("XRACK_LIGHT_GRID").unwrap_or_default(),
                std::env::var("XRACK_ATLAS_QUADS").unwrap_or_default(),
                include_str!("../rdg/tables.rs"),
            ),
            // Vertex addressing and occlusion are part of the measured work.
            (
                include_str!("render_world/triangles.wgsl"),
                include_str!("render_world/resident.wgsl"),
                include_str!("render_world/stream.wgsl"),
                include_str!("render_world/depth.wgsl"),
            ),
            std::env::var("XRACK_XRG_PROFILE_TAG").unwrap_or_default(),
            budget,
            (
                include_str!("scene.wgsl"),
                include_str!("material_layers.wgsl"),
            ),
            include_str!("light_eval.wgsl"),
            super::xrg_view::profile(device),
        );
        let mut digest = DefaultHasher::new();
        if shared {
            signature.hash(&mut digest);
        }
        let cache = if active && !(shared && tune) {
            std::env::var_os("XRACK_XRG_PROFILE_CACHE")
                .and_then(|dir| Cache::open(dir.into(), device, "frame", true, signature))
        } else {
            None
        };
        Some(Box::new(Self {
            tune,
            replay,
            shared,
            forward: 0,
            namespace: digest.finish(),
            size: [0; 2],
            validation: None,
            measurement: None,
            budget,
            cache,
            trace: std::env::var_os("XRACK_XRG_TRACE").is_some(),
            selector: Selector::responsive(),
            previous: None,
            current: None,
            pending: None,
            shape: Signature::default(),
            choice: Strategy::Joint,
            frames: 0,
        }))
    }

    fn poll(&mut self) {
        let Some(mut job) = self.pending.take() else {
            return;
        };
        let ns = match job.ns.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) if job.age < 120 => {
                job.age += 1;
                self.pending = Some(job);
                return;
            }
            _ => None,
        };
        if self.trace {
            eprintln!("xrg-frame-sample ticket={} clock=gpu ns={ns:?}", job.ticket);
        }
        if let Some(report) = self.selector.complete(job.ticket, ns) {
            if self.trace {
                eprintln!("xrg-frame-decision {report:?}");
            }
            if let Some(cache) = &mut self.cache
                && let Some((p, median)) = self.selector.stable(report.key)
            {
                cache.store(report.key, [p.index() as u64, median, 0, 0]);
            }
        }
    }

    pub fn begin(&mut self, target: &wgpu::Texture, scale: f32) {
        self.frames = self.frames.wrapping_add(1);
        self.poll();
        self.current = None;
        self.validation = None;
        self.size = [target.width(), target.height()];
        self.measurement = None;
        self.choice = Strategy::Joint;
        self.shape = Signature::default();
        (
            target.width(),
            target.height(),
            target.format(),
            scale.to_bits(),
        )
            .hash(&mut self.shape.digest);
        let Some(key) = self.previous else {
            return;
        };
        if self.shared && self.tune {
            return;
        }
        if let Some(cache) = &mut self.cache
            && self.selector.winner(key).is_none()
        {
            if !cache.ready() {
                return;
            }
            if let Some([index, ns, 0, 0]) = cache.lookup(key)
                && let Ok(i) = usize::try_from(index)
                && let Some(&choice) = Strategy::ALL.get(i)
                && self.selector.restore(key, choice, ns)
                && self.trace
            {
                eprintln!("xrg-frame-restored {key} {choice:?} {ns}");
            }
        }
        if self.tune {
            let d = self
                .selector
                .choose(key, Strategy::Joint, self.pending.is_none());
            self.choice = d.path;
            self.current = Some((key, d));
        } else if let Some(p) = self.selector.winner(key) {
            self.choice = p;
        }
    }

    pub(crate) fn exclusive(&self) -> bool {
        self.tune && !self.shared
    }
    fn begin_measurement(
        &mut self,
        receiver_pending: bool,
        mut prepare_generic: impl FnMut() -> Result<bool, String>,
    ) -> Option<mpsc::SyncSender<Option<u64>>> {
        if self.shared {
            let previous = self.previous?;
            let (first, second) = Strategy::challengers(self.forward);
            let mut family = crate::specialization::Family::new(
                "forward graph",
                3,
                Strategy::Joint.named(),
                first.named(),
            );
            if let Some(second) = second {
                family = family.with_third(second.named());
            }
            let key = (previous, self.namespace);
            if self.replay {
                let current = if self.forward == 0 {
                    true
                } else if let Some(hint) = family.cached(self.size, key) {
                    self.choice = hint;
                    true
                } else {
                    false
                };
                if current
                    && crate::specialization::joint::restore(self.size, (key, self.choice as u8))
                        .is_some()
                {
                    return None;
                }
                if !self.tune {
                    return None;
                }
            }
            let proposal = if self.forward != 0 {
                let p = family
                    .prepare_frame(self.size, key)
                    .while_pending(|strategy| receiver_pending && strategy == Strategy::Original)
                    .propose()?;
                if self.forward & 1 != 0 && p.value == Strategy::Original && p.incumbent != p.value
                {
                    match prepare_generic() {
                        Ok(true) => {}
                        state => {
                            // Keep drawing the incumbent. A mixed or incomplete
                            // shader set cannot be used as a GPU observation.
                            self.choice = p.incumbent;
                            p.unavailable(state.is_err());
                            if let Err(error) = state {
                                tracing::warn!(%error, "XRG receiver preparation failed");
                            }
                            return None;
                        }
                    }
                }
                self.choice = p.value;
                // A blocked generic receiver draws the current incumbent.
                // Other ready stages can compare that exact configuration.
                // Joint keys include the receiver and change on a switch.
                let waiting = receiver_pending && !p.sampling() && p.value == p.incumbent;
                (!p.stable() && !waiting).then_some(p)
            } else {
                None
            };
            let (tx, check) = if let Some(p) = proposal {
                p.graph()?
            } else {
                // Local choices can interact even without a receiver rewrite.
                crate::specialization::joint::compare(self.size, (key, self.choice as u8))?
            };
            self.validation = Some((previous, check));
            return Some(tx);
        }
        if self.current.as_ref()?.1.ticket.is_none() {
            return None;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.measurement = Some(rx);
        Some(tx)
    }
    pub(super) fn view(
        &mut self,
        planner: Option<&mut super::render_world::Planner>,
        device: &wgpu::Device,
        pipelines: &mut super::Pipelines,
        plan: Plan,
        shape: impl Hash,
    ) -> Plan {
        use xrg_plans::graph::view::ForwardChoice;
        self.shape.add(plan, shape);
        // Record the first draw too. Bundles can hide the same demand from
        // every later frame until the receiver changes.
        pipelines.begin_receiver_trials(
            device,
            self.frames,
            self.shared && self.tune && plan.receiver_taps != 0,
        );
        if self.shared {
            crate::specialization::joint::view_signature(self.shape.digest.finish());
        }
        let Some(planner) = planner.filter(|_| plan.tasks > 0) else {
            return plan;
        };
        let choice = match self.choice {
            Strategy::Original => ForwardChoice::Original,
            Strategy::Receiver => ForwardChoice::Receiver,
            Strategy::Joint => ForwardChoice::Joint,
        };
        planner.measured(choice, self.choice.apply(plan))
    }

    pub(crate) fn submission(&mut self, mask: u16, worker: bool) {
        // Timestamp readback is diagnostic, not a different scene. Including
        // it would invalidate every measurement on alternating sampling frames.
        let logical = mask & !(1 << crate::render_graph::Stage::Readback as usize);
        (logical, worker).hash(&mut self.shape.digest);
    }

    pub fn end(&mut self, submitted: bool) {
        self.previous = if submitted { self.shape.key() } else { None };
        self.forward = self.shape.choices();
        if self.shared && submitted && self.shape.views > 0 {
            self.previous = Some(self.shape.digest.finish());
        }
        if let Some((expected, valid)) = self.validation.take() {
            valid.set(self.previous == Some(expected));
        }
        if self.trace {
            eprintln!(
                "xrg-frame,{},{:?},{},{:?}",
                self.frames, self.previous, self.shape.views, self.choice
            );
        }
        let Some((expected, decision)) = self.current.take() else {
            return;
        };
        if self.previous != Some(expected) {
            self.selector.defer(expected, decision);
            return;
        }
        if let Some(ticket) = decision.ticket {
            if let Some(ns) = self.measurement.take() {
                self.pending = Some(Pending { ticket, ns, age: 0 });
            } else {
                self.selector.defer(expected, decision);
            }
        }
    }
}

impl super::SceneRenderer {
    pub(crate) fn begin_forward_measurement(
        &mut self,
        device: &wgpu::Device,
    ) -> Option<mpsc::SyncSender<Option<u64>>> {
        let controller = self.frame_controller.as_mut()?;
        let pending = self
            .scene
            .as_ref()
            .is_some_and(|s| s.pipelines.receiver_pending());
        controller.begin_measurement(pending, || {
            self.scene
                .as_mut()
                .map_or(Ok(true), |s| s.pipelines.prepare_receiver_trials(device))
        })
    }
}

impl crate::Renderer {
    /// One soft budget over all views, UI layers and transient targets.
    /// Unavailable and in-flight resources count towards pressure but are
    /// never candidates for eviction.
    pub(crate) fn xrg_trim_frame(&mut self) {
        let Some(controller) = self.scene3d.frame_controller.as_ref() else {
            return;
        };
        let Some(limit) = controller.budget else {
            return;
        };
        let (trace, frames) = (controller.trace, controller.frames);
        let usage = self.trim_frame_caches(limit);
        let (views, layers, transient) =
            (usage.viewport_bytes, usage.ui_bytes, usage.transient_bytes);
        if trace {
            eprintln!(
                "xrg-budget,{},{limit},{views},{layers},{transient},{}",
                frames,
                (views + layers + transient).saturating_sub(limit)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn view_order_and_scopes_are_part_of_the_frame() {
        let plan = Plan {
            ao_first: true,
            geometry_first: false,
            receiver_taps: 16,
            single_shadow: true,
            tasks: 6,
        };
        let stamp = |views: &[u32]| {
            let mut sig = Signature::default();
            for &size in views {
                sig.add(plan, size);
            }
            sig.key()
        };
        assert_ne!(stamp(&[720, 2160]), stamp(&[2160, 720]));
        assert_ne!(stamp(&[720]), stamp(&[720, 720]));
        assert_eq!(stamp(&[]), None);
        let mut sig = Signature::default();
        sig.add(Plan::default(), 1280);
        assert_eq!(sig.key(), None);
        assert_eq!(sig.choices(), 0);
        sig.add(
            Plan {
                ao_first: true,
                ..Plan::default()
            },
            1280,
        );
        assert_eq!(sig.choices(), 2);
        sig.add(
            Plan {
                receiver_taps: 4,
                ..Plan::default()
            },
            1280,
        );
        assert_eq!(sig.choices(), 3);
        assert_eq!(Strategy::challengers(1), (Strategy::Original, None));
        assert_eq!(Strategy::challengers(2), (Strategy::Original, None));
        let (first, second) = Strategy::challengers(sig.choices());
        assert_eq!(first.apply(plan).receiver_taps, plan.receiver_taps);
        assert_eq!(first.apply(plan).single_shadow, plan.single_shadow);
        assert!(!first.apply(plan).ao_first);
        assert_eq!(second, Some(Strategy::Original));
        let original = Strategy::Original.apply(plan);
        assert!(!original.ao_first && original.receiver_taps == 0);
        let shader = Strategy::Receiver.apply(plan);
        assert!(!shader.ao_first && shader.receiver_taps == 16);
        assert_eq!(plan, Strategy::Joint.apply(plan));
    }
    #[test]
    fn in_flight_images_are_retained_until_completion() -> Result<(), Box<dyn std::error::Error>> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let mut pool = crate::transient_textures::TransientTextures::default();
        pool.set_limit(8192);
        pool.begin_frame();
        let a = pool.acquire(&device, [16, 16]);
        let b = pool.acquire(&device, [16, 16]);
        assert_ne!(a.0, b.0);
        assert_eq!(pool.trim_idle(0), 2048);
        queue.submit([]);
        pool.finish_frame(&queue);
        device.poll(wgpu::PollType::wait_indefinitely())?;
        assert_eq!(pool.trim_idle(1024), 1024);
        assert_eq!(pool.usage().cache_limit, 8192);
        assert_eq!(pool.usage().evictions, 1);
        pool.begin_frame();
        assert!(pool.acquire(&device, [16, 16]).1);
        Ok(())
    }
}
