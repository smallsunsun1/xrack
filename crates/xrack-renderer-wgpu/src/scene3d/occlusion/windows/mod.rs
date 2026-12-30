//! Cache a single MLIR specialization per radius. Workgroup geometry changes
//! only the launch metadata of soften, which uses global invocation IDs and
//! has no barriers, shared memory or inter-invocation dependencies.
use super::{Evaluator, occlusion_source, screen_depth};
use crate::specialization::timing::{Candidate, Decision, Selector};
use crate::{
    scene3d::{
        xrs_compile::{self, Slot},
        xrs_profile,
    },
    viewport_gpu_timing::profile::{Meter, Probe},
};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};
use xrg_plans::graph::naga_ir::{self, WindowPass};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct Key {
    size: [u32; 2],
    radius: u32,
    evaluation: Option<(usize, u32)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
enum Group {
    Square,
    Wide,
    Row,
}
impl Candidate for Group {
    const ALL: [Self; 3] = [Self::Square, Self::Wide, Self::Row];
    fn index(self) -> usize {
        self as usize
    }
}
impl Group {
    fn preferred(device: &wgpu::Device) -> Self {
        let shape = crate::scene3d::xrg_view::profile(device).workgroup();
        Self::ALL
            .into_iter()
            .find(|g| g.shape() == shape && g.usable(&device.limits()))
            .unwrap_or(Self::Square)
    }
    fn shape(self) -> [u32; 2] {
        match self {
            Self::Square => [8, 8],
            Self::Wide => [16, 4],
            Self::Row => [32, 4],
        }
    }
    fn usable(self, limits: &wgpu::Limits) -> bool {
        let [x, y] = self.shape();
        x <= limits.max_compute_workgroup_size_x
            && y <= limits.max_compute_workgroup_size_y
            && x * y <= limits.max_compute_invocations_per_workgroup
    }
}

struct Profile {
    period: f32,
    initial: Group,
    meter: Meter,
    selector: Selector<Key, Group>,
    cache: Option<xrs_profile::Cache>,
    trace: bool,
    max_dispatch: u32,
    #[cfg(test)]
    reports: Vec<crate::specialization::timing::Report<Key, Group>>,
    #[cfg(test)]
    restored: usize,
    #[cfg(test)]
    actual: Option<Group>,
}

impl Profile {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, dir: Option<PathBuf>) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let limits = device.limits();
        let period = queue.get_timestamp_period();
        if !period.is_finite() || period <= 0. || !Group::ALL.iter().all(|g| g.usable(&limits)) {
            return None;
        }
        let cache = dir.and_then(|dir| {
            xrs_profile::Cache::open(
                dir,
                device,
                "ao",
                true,
                (
                    "predicate-v1",
                    occlusion_source(),
                    Group::ALL.map(Group::shape),
                    limits.max_compute_workgroup_size_x,
                    limits.max_compute_workgroup_size_y,
                ),
            )
        });
        Some(Self {
            period,
            initial: Group::preferred(device),
            meter: Meter::default(),
            selector: Selector::responsive(),
            cache,
            trace: std::env::var_os("XRACK_XRG_TRACE").is_some(),
            max_dispatch: limits.max_compute_workgroups_per_dimension,
            #[cfg(test)]
            reports: Vec::new(),
            #[cfg(test)]
            restored: 0,
            #[cfg(test)]
            actual: None,
        })
    }

    fn poll(&mut self, device: &wgpu::Device) {
        self.meter.poll(device, |id, ns| {
            if let Some(report) = self.selector.complete(id, ns) {
                if self.trace {
                    eprintln!("xrs-ao {report:?}");
                }
                if let Some(cache) = &mut self.cache
                    && let Some((g, baseline)) = self.selector.stable(report.key)
                {
                    cache.store(report.key, [g.index() as u64, baseline, 0, 0]);
                }
                #[cfg(test)]
                self.reports.push(report);
            }
        });
    }

    fn choose(&mut self, device: &wgpu::Device, key: Key) -> Option<Decision<Group>> {
        self.poll(device);
        // Never dispatch an alternative which would exceed the dimension cap.
        if Group::ALL.iter().any(|g| {
            key.size
                .into_iter()
                .zip(g.shape())
                .any(|(size, lanes)| size.div_ceil(lanes) > self.max_dispatch)
        }) {
            return None;
        }
        if self.selector.winner(key).is_none()
            && let Some(cache) = &mut self.cache
        {
            if !cache.ready() {
                return None;
            }
            if let Some([index, ns, 0, 0]) = cache.lookup(key)
                && let Ok(i) = usize::try_from(index)
                && let Some(&g) = Group::ALL.get(i)
                && self.selector.restore(key, g, ns)
            {
                if self.trace {
                    eprintln!("xrs-ao-restore {key:?} {g:?} {ns}");
                }
                #[cfg(test)]
                {
                    self.restored += 1;
                }
            }
        }
        Some(
            self.selector
                .choose(key, self.initial, self.meter.available()),
        )
    }

    fn probe(&mut self, device: &wgpu::Device, decision: Decision<Group>) -> Option<Probe> {
        let ticket = decision.ticket?;
        let probe = self.meter.begin(device, self.period, ticket, 1);
        if probe.is_none() {
            self.selector.complete(ticket, None);
        }
        probe
    }
}

pub(super) struct Windows {
    pass: WindowPass,
    initial: Group,
    prepared: [Option<(Key, crate::specialization::Prepared<Group>)>; 2],
    background: bool,
    programs: [Slot<Arc<naga_ir::Window>>; 2],
    pub(super) slots: [[Slot<Evaluator>; 3]; 2],
    profile: Option<Box<Profile>>,
}

impl Windows {
    pub(super) fn fixed(pass: WindowPass, background: bool) -> Self {
        Self {
            pass,
            initial: Group::Square,
            prepared: [None; 2],
            background,
            programs: Default::default(),
            slots: Default::default(),
            profile: None,
        }
    }

    pub(super) fn selected(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        let mode = crate::optimization::setting("XRACK_XRG_AO").ok()?;
        let pass = match mode.as_str() {
            "fixed" => WindowPass::Fixed,
            "unroll" => WindowPass::Unroll,
            "interior" => WindowPass::Interior,
            "predicate" | "tune" => WindowPass::Predicate,
            _ => return None,
        };
        let mut windows = Self::fixed(pass, xrs_compile::prewarm());
        if mode == "tune" {
            // The original 8x8 dispatch remains the fallback without timestamps.
            // Only the active selector uses the device-specific seed.
            windows.profile = Profile::new(
                device,
                queue,
                std::env::var_os("XRACK_XRG_PROFILE_CACHE").map(Into::into),
            )
            .map(Box::new);
        }
        Some(windows)
    }

    fn program(
        slot: &Slot<Arc<naga_ir::Window>>,
        radius: u32,
        pass: WindowPass,
        background: bool,
    ) -> Option<&Arc<naga_ir::Window>> {
        static LIBRARY: OnceLock<Result<wgpu::naga::Module, String>> = OnceLock::new();
        slot.request(background, || {
            move || {
                let lib = LIBRARY
                    .get_or_init(|| naga_ir::parse_wgsl(&occlusion_source()))
                    .as_ref()
                    .map_err(Clone::clone)?;
                let code = naga_ir::specialize_window(lib, "soften", radius, pass, false)?;
                Ok(Arc::new(code))
            }
        })
    }

    pub(super) fn get(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
        amount: f32,
        evaluation: Option<(usize, u32)>,
    ) -> Option<(&Evaluator, Option<Probe>)> {
        // Only a hint. The shader rechecks the rounded radius for every invocation.
        #[cfg(test)]
        if let Some(p) = &mut self.profile {
            p.actual = None;
        }
        let slot = usize::from(1.5 + 1.5 * amount > 2.);
        let key = Key {
            size,
            radius: slot as u32 + 1,
            evaluation,
        };
        let program = Self::program(&self.programs[slot], key.radius, self.pass, self.background)?;
        let variants = &self.slots[slot];
        let managed = self.profile.as_ref().and_then(|p| {
            let prepared = &mut self.prepared[slot];
            #[cfg(test)]
            if crate::specialization::previous() {
                *prepared = None;
            }
            if prepared.as_ref().is_none_or(|(k, _)| *k != key) {
                let family = crate::specialization::Family::generated(
                    "AO workgroup",
                    1,
                    program.candidates,
                    p.initial,
                    |group| {
                        let g = Group::ALL.into_iter().find(|g| g.shape() == group)?;
                        let within = size
                            .into_iter()
                            .zip(group)
                            .all(|(n, k)| n.div_ceil(k) <= p.max_dispatch);
                        within.then_some((["8x8", "16x4", "32x4"][g.index()], g))
                    },
                )?;
                *prepared = Some((
                    key,
                    family.prepare(
                        size,
                        (
                            key.radius,
                            key.evaluation,
                            program.steps,
                            program.candidates,
                        ),
                    ),
                ));
            }
            prepared
                .as_ref()?
                .1
                .while_pending(|group| variants[group.index()].pending())
                .propose()
                .map(|p| p.participate(crate::specialization::joint::Stage::Soften))
        });
        let decision = if managed.is_none() && program.candidates[0] != [0, 0] {
            self.profile.as_mut().and_then(|p| p.choose(device, key))
        } else {
            None
        };
        let shape = managed
            .as_ref()
            .map_or_else(|| decision.map_or(self.initial, |d| d.path), |d| d.value);
        let target = &variants[shape.index()];
        let pipeline = target.request(self.background, || {
            let device = device.clone();
            let program = Arc::clone(program);
            move || {
                let [x, y] = shape.shape();
                let module = program.workgroup_variant([x, y])?;
                let mut result = Evaluator::from_source(
                    &device,
                    screen_depth::Mode::Flat,
                    "soften",
                    wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(module)),
                );
                result.group = [x, y];
                Ok(result)
            }
        });
        if let Some(pipeline) = pipeline {
            #[cfg(test)]
            if let Some(p) = &mut self.profile {
                p.actual = Some(shape);
            }
            let probe = if let Some(plan) = managed {
                plan.arm(1)
            } else {
                decision.and_then(|d| self.profile.as_mut()?.probe(device, d))
            };
            return Some((pipeline, probe));
        }
        // A cold candidate must not consume a sample or introduce a second
        // dispatch. Prefer a resident winner while the compiler catches up.
        let mut fallback = Group::Square;
        if let Some(plan) = managed {
            fallback = plan.incumbent;
            plan.unavailable(matches!(target.get(), Some(None)));
        }
        if let (Some(profile), Some(d)) = (&mut self.profile, decision) {
            fallback = profile.selector.winner(key).unwrap_or(Group::Square);
            if profile.meter.available() {
                profile.selector.defer(key, d);
            }
        }
        if matches!(target.get(), Some(None)) {
            self.profile = None;
        }
        let resident = variants[fallback.index()]
            .get()
            .and_then(Option::as_ref)
            .or_else(|| variants.iter().find_map(|s| s.get()?.as_ref()))?;
        #[cfg(test)]
        if let Some(p) = &mut self.profile {
            p.actual = Group::ALL.into_iter().find(|g| g.shape() == resident.group);
        }
        Some((resident, None))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
