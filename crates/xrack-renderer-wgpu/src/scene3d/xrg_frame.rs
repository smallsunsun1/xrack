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
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc,
};
use xrg_plans::graph::adaptive::{Candidate, Decision, Selector};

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
    timestamps: bool,
    measurement: Option<mpsc::Receiver<Option<u64>>>,
    trace: bool,
    cache: Option<Cache>,
    selector: Selector<u64, Strategy>,
    previous: Option<u64>,
    pending: Option<Pending>,
    current: Option<(u64, Decision<Strategy>)>,
    shape: Signature,
    host: Option<Instant>,
    started: Instant,
    choice: Strategy,
    pub(crate) budget: Option<u64>,
    pub(crate) frames: u64,
}
impl Controller {
    pub fn new(device: &wgpu::Device) -> Option<Box<Self>> {
        let variable = std::env::var("XRACK_XRG_VIEW");
        let tune = variable.as_deref() == Ok("tune");
        let active = tune || variable.as_deref() == Ok("auto");
        let budget = std::env::var("XRACK_XRG_FRAME_BUDGET")
            .ok()
            .and_then(|v| v.parse().ok());
        if !active && budget.is_none() {
            return None;
        }
        let timestamps = device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let cache = if active {
            std::env::var_os("XRACK_XRG_PROFILE_CACHE").and_then(|dir| {
                Cache::open(
                    dir.into(),
                    device,
                    "frame",
                    true,
                    (
                        (
                            "forward-ui-v9",
                            (
                                std::env::var("XRACK_LIGHT_FALLOFF").unwrap_or_default(),
                                std::env::var("XRACK_LIGHT_TAIL").unwrap_or_default(),
                                std::env::var("XRACK_LIGHT_PAIR").unwrap_or_default(),
                                std::env::var("XRACK_VIEW_IMAGE").unwrap_or_default(),
                                std::env::var("XRACK_UI_BIND_CACHE").unwrap_or_default(),
                                std::env::var("XRACK_WINDOW_RESOLVE").unwrap_or_default(),
                                std::env::var("XRACK_LAYER_SCHEDULE").unwrap_or_default(),
                            ),
                            std::env::var("XRACK_XRG_SUBMISSION").unwrap_or_default(),
                            std::env::var("XRACK_LIGHT_GRID").unwrap_or_default(),
                            std::env::var("XRACK_ATLAS_QUADS").unwrap_or_default(),
                            include_str!("../frame/submission.rs"),
                        ),
                        timestamps,
                        // Vertex addressing and occlusion are part of the measured work.
                        (
                            include_str!("render_world/triangles.wgsl"),
                            include_str!("render_world/resident.wgsl"),
                            include_str!("render_world/stream.wgsl"),
                            include_str!("render_world/depth.wgsl"),
                        ),
                        std::env::var("XRACK_XRG_PROFILE_TAG").unwrap_or_default(),
                        budget,
                        include_str!("scene.wgsl"),
                        include_str!("light_eval.wgsl"),
                        super::xrg_view::profile(device),
                    ),
                )
            })
        } else {
            None
        };
        Some(Box::new(Self {
            tune,
            timestamps,
            measurement: None,
            budget,
            cache,
            trace: std::env::var_os("XRACK_XRG_TRACE").is_some(),
            selector: Selector::responsive(),
            previous: None,
            current: None,
            pending: None,
            shape: Signature::default(),
            started: Instant::now(),
            host: None,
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
            eprintln!(
                "xrg-frame-sample ticket={} clock={} ns={ns:?}",
                job.ticket,
                if self.timestamps { "gpu" } else { "host" }
            );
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
        let start = self.host.take();
        self.started = start.unwrap_or_else(Instant::now);
        self.frames = self.frames.wrapping_add(1);
        self.poll();
        self.current = None;
        self.measurement = None;
        self.choice = Strategy::Joint;
        self.shape = Signature::default();
        // Host-update and renderer-only intervals are not interchangeable.
        (
            target.width(),
            target.height(),
            target.format(),
            scale.to_bits(),
            self.timestamps,
            !self.timestamps && start.is_some(),
        )
            .hash(&mut self.shape.digest);
        let Some(key) = self.previous else {
            return;
        };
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

    pub(crate) fn is_tuning(&self) -> bool {
        self.tune
    }
    pub(crate) fn begin_measurement(&mut self) -> Option<mpsc::SyncSender<Option<u64>>> {
        if !self.timestamps || self.current.as_ref()?.1.ticket.is_none() {
            return None;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.measurement = Some(rx);
        Some(tx)
    }
    pub(super) fn view(
        &mut self,
        planner: Option<&mut super::render_world::Planner>,
        plan: Plan,
        shape: impl Hash,
    ) -> Plan {
        use xrg_plans::graph::view::ForwardChoice;
        self.shape.add(plan, shape);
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

    pub(crate) fn submission(&mut self, mask: u16, enabled: bool) -> bool {
        // Timestamp readback is diagnostic, not a different scene. Including
        // it would invalidate every measurement on alternating sampling frames.
        let logical = mask & !(1 << crate::render_graph::Stage::Readback as usize);
        (logical, enabled).hash(&mut self.shape.digest);
        enabled && self.choice == Strategy::Joint
    }

    pub fn end(&mut self, queue: &wgpu::Queue, submitted: bool) {
        self.previous = if submitted { self.shape.key() } else { None };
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
            if self.timestamps {
                if let Some(ns) = self.measurement.take() {
                    self.pending = Some(Pending { ticket, ns, age: 0 });
                } else {
                    self.selector.defer(expected, decision);
                }
                return;
            }
            let start = self.started;
            let (tx, ns) = mpsc::sync_channel(1);
            queue.on_submitted_work_done(move || {
                let elapsed = start.elapsed().as_nanos().min(u64::MAX as u128) as u64;
                let _ = tx.try_send(Some(elapsed));
            });
            self.pending = Some(Pending { ticket, ns, age: 0 });
        }
    }
}

impl crate::Renderer {
    /// Optional timestamp before the host advances simulation and layout.
    /// One marker is consumed by the next frame. No GPU waits are introduced.
    #[doc(hidden)]
    pub fn xrg_frame_start(&mut self, at: Instant) {
        if let Some(state) = self.scene3d.frame_controller.as_mut() {
            state.host = Some(at);
        }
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
        let mut views = self.viewport_textures.cached_texture_bytes();
        let mut layers = self.retained_layers.resident_bytes();
        let transient = self
            .scene3d
            .transient_textures
            .trim_idle(limit.saturating_sub(views + layers));
        if views + layers + transient > limit {
            views = self
                .viewport_textures
                .trim_idle(limit.saturating_sub(layers + transient));
            self.viewport_textures.finish_canvas_frame(&mut self.canvas);
            layers = self
                .retained_layers
                .trim_idle(&mut self.canvas, limit.saturating_sub(views + transient));
        }
        if controller.trace {
            eprintln!(
                "xrg-budget,{},{limit},{views},{layers},{transient},{}",
                controller.frames,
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
