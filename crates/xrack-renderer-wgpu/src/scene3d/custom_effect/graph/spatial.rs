//! Joint effect scheduling. All variants refer to the same immutable image
//! versions. Only the chosen plan acquires attachments or records GPU work.
use super::*;
use crate::scene3d::xrs_profile;
use std::hash::{DefaultHasher, Hash, Hasher};
use xrack_painter::renderer::programs::DevicePrograms as _;

use crate::viewport_gpu_timing::profile::{Meter, Probe};
use xrg_plans::graph::{
    adaptive::{Candidate, Selector},
    naga_ir::{self, NeighborhoodPath, PointEffect, TileLimit},
};

pub(super) fn signature(key: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    key.hash(&mut h);
    h.finish()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Policy {
    Point,
    Raster,
    Tile,
    Auto,
    Tune,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Choice {
    Split,
    Raster,
    Tile,
}
impl Candidate for Choice {
    const ALL: [Self; 3] = [Self::Split, Self::Raster, Self::Tile];
    fn index(self) -> usize {
        self as usize
    }
}

pub(super) enum KernelProgram {
    Draw(Program),
    Dispatch {
        pipeline: wgpu::ComputePipeline,
        group: [u32; 2],
        shared_bytes: u32,
    },
}

impl Joined {
    pub(in super::super) fn fragment(&self) -> Option<&Program> {
        match &self.program {
            KernelProgram::Draw(p) => Some(p),
            _ => None,
        }
    }
    pub(in super::super) fn dispatch(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        chain: &Chain,
        source: &wgpu::TextureView,
        dest: &Attachment,
    ) -> bool {
        let KernelProgram::Dispatch {
            pipeline, group, ..
        } = &self.program
        else {
            return false;
        };
        let [w, h] = dest.size;
        let mut data = Vec::with_capacity(48 + 16 * self.stages.len());
        append_floats(&mut data, [w as f32, h as f32]);
        data.resize(48, 0);
        self.append_uniforms(&mut data, chain);
        let uniform = buffer(
            ctx.device,
            "XRS neighborhood parameters",
            &data,
            wgpu::BufferUsages::UNIFORM,
        );
        let bindings = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRS neighborhood inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&dest.view),
                },
            ],
        });
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            ctx.encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("XRS neighborhood"),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(w.div_ceil(group[0]), h.div_ceil(group[1]), 1);
        true
    }
}

fn compute(
    device: &wgpu::Device,
    module: wgpu::naga::Module,
    group: [u32; 2],
    shared_bytes: u32,
) -> Result<KernelProgram, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRS neighborhood"),
        source: wgpu::ShaderSource::Naga(Cow::Owned(module)),
    });
    let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("XRS neighborhood"),
        layout: None,
        module: &shader,
        entry_point: Some("xrs_neighborhood"),
        compilation_options: Default::default(),
        cache: None,
    });
    if let Some(error) = pollster::block_on(scope.pop()) {
        return Err(error.to_string());
    }
    Ok(KernelProgram::Dispatch {
        pipeline,
        group,
        shared_bytes,
    })
}

// A small root transform may be cheaper to repeat in its consumers than to
// store and read once. Never clone an external write, a spatial computation,
// or a node feeding a join, another format, or an unproven shader.
fn fanout(keys: &mut [PassKey], parts: &[Option<PointEffect>]) -> Vec<Option<usize>> {
    let mut consumers = vec![Vec::new(); keys.len()];
    let mut prefixes = vec![None; keys.len()];
    for (i, k) in keys.iter().enumerate() {
        for &dep in &k.inputs {
            consumers[dep].push(i);
        }
    }
    for (i, users) in consumers.iter().enumerate() {
        let Some(head) = &parts[i] else {
            continue;
        };
        if !(2..=3).contains(&users.len())
            || !keys[i].inputs.is_empty()
            || keys[i].desc.storage == 0
            || head.offsets().len() != 1
            || head.cost() * (users.len() - 1) > 32
            || !users.iter().all(|&j| {
                keys[j].inputs == [i]
                    && keys[j].desc.storage == keys[i].desc.storage
                    && parts[j].as_ref().is_some_and(|e| e.offsets().len() == 1)
            })
        {
            continue;
        }
        for &j in users {
            prefixes[j] = Some(i);
            keys[j].inputs.clear();
            // Distinguish the rewritten consumer from every original kernel.
            keys[j].desc.kernel = (keys.len() + j + 1) as u32;
        }
    }
    prefixes
}

struct Variant {
    compiled: Compiled,
    work: usize,
    device: xrg_plans::graph::cost::Device,
}
impl Variant {
    fn bytes(&self, textures: &[TextureClass]) -> u64 {
        let mut slots = 0;
        let mut bytes = 0;
        for id in &self.compiled.schedule.order {
            let i = id.index();
            if self.compiled.schedule.bindings[i].is_some_and(|v| v.slot == Some(slots)) {
                slots += 1;
                bytes += texture_bytes(textures[i].0, textures[i].1);
            }
        }
        bytes
    }
}

fn link_variant(
    device: &wgpu::Device,
    passes: &[PassKey],
    parts: &[Option<PointEffect>],
    base: &ImagePlan,
    choice: Choice,
    shallow: bool,
    trace: bool,
) -> Result<Option<Variant>, String> {
    let mut keys = passes.to_vec();
    let prefixes = fanout(&mut keys, parts);
    let mut eligible: Vec<_> = parts.iter().map(Option::is_some).collect();
    if shallow {
        // Do not recursively expand a multi-stencil region in the raster
        // candidate. Keep the last neighborhood and its pointwise tail.
        let mut downstream = false;
        for i in (0..keys.len()).rev() {
            if !eligible[i] {
                downstream = false;
                continue;
            }
            if parts[i].as_ref().is_some_and(|p| p.offsets().len() > 1) {
                if downstream {
                    eligible[i] = false;
                }
                downstream = true;
            }
            if i == 0
                || keys[i].inputs.as_slice() != [i - 1]
                || keys[i].desc.storage != keys[i - 1].desc.storage
            {
                downstream = false;
            }
        }
    }
    let schedule = plan(&keys, Backend::Mlir, trace, &eligible)?;
    // Compiling the same program twice would waste cold-start time and
    // give the selector duplicate candidates on ordinary point chains.
    if schedule.as_ref() == base && prefixes.iter().all(Option::is_none) {
        return Ok(None);
    }
    let mut programs = HashMap::new();
    let mut work = 0;
    let limits = device.limits();
    let metal = device.adapter_info().backend == wgpu::Backend::Metal;
    for &id in &schedule.order {
        let mut stages: Vec<_> = schedule.stages(id).into_iter().map(|v| v.index()).collect();
        let replay = prefixes[stages[0]];
        if let Some(prefix) = replay {
            stages.insert(0, prefix);
        }
        if stages.len() == 1 {
            continue;
        }
        let effects = stages
            .iter()
            .map(|&i| parts[i].as_ref().ok_or("missing local effect"))
            .collect::<Result<Vec<_>, _>>()?;
        // For a duplicated point transform a dispatch needs no shared
        // storage. Still compare it against fragment replay and writeback.
        let program = if effects.iter().any(|e| e.offsets().len() > 1)
            || (replay.is_some() && choice == Choice::Tile)
        {
            let path = if choice == Choice::Tile {
                NeighborhoodPath::Compute
            } else {
                NeighborhoodPath::Raster
            };
            let code = naga_ir::compile_neighborhood(
                &effects,
                TileLimit {
                    lanes: limits.max_compute_invocations_per_workgroup.min(256),
                    bytes: limits.max_compute_workgroup_storage_size,
                },
                path,
                metal,
                trace,
            )?;
            if trace {
                eprintln!(
                    "xrs-neighborhood {stages:?} path={path:?} group={:?} shared={} barriers={} replay={} \n{}\n{}",
                    code.group,
                    code.shared_bytes,
                    code.barriers,
                    code.replay_work,
                    code.before,
                    code.after
                );
            }
            work += code.replay_work;
            if path == NeighborhoodPath::Compute {
                if code.group[0] > limits.max_compute_workgroup_size_x
                    || code.group[1] > limits.max_compute_workgroup_size_y
                    || !HDR_FORMAT
                        .guaranteed_format_features(device.features())
                        .allowed_usages
                        .contains(wgpu::TextureUsages::STORAGE_BINDING)
                {
                    return Err("unsupported storage output or workgroup".into());
                }
                compute(device, code.module, code.group, code.shared_bytes)?
            } else {
                KernelProgram::Draw(Program::from_shader(
                    device,
                    "",
                    (DepthInput::None, false),
                    0,
                    (0, ShaderTextureKinds::PLANAR),
                    HDR_FORMAT,
                    wgpu::ShaderSource::Naga(Cow::Owned(code.module)),
                )?)
            }
        } else {
            let code = naga_ir::fuse_effects(&effects, metal, trace)?;
            KernelProgram::Draw(Program::from_shader(
                device,
                "",
                (DepthInput::None, false),
                0,
                (0, ShaderTextureKinds::PLANAR),
                HDR_FORMAT,
                wgpu::ShaderSource::Naga(Cow::Owned(code.module)),
            )?)
        };
        programs.insert(id.index(), Joined { program, stages });
    }
    Ok(Some(Variant {
        compiled: Compiled {
            schedule,
            programs: Arc::new(programs),
        },
        work,
        device: crate::scene3d::xrg_view::profile(device),
    }))
}

pub(super) struct Variants {
    options: [Option<Variant>; 3],
}
impl Variants {
    pub fn build(
        device: &wgpu::Device,
        passes: &[PassKey],
        backend: Backend,
        policy: Policy,
        trace: bool,
    ) -> Result<Self, String> {
        let base = prepare(device, passes, backend, trace)?;
        let mut options = [
            Some(Variant {
                compiled: base,
                work: 0,
                device: crate::scene3d::xrg_view::profile(device),
            }),
            None,
            None,
        ];
        if policy == Policy::Point {
            return Ok(Self { options });
        }
        let parts: Vec<_> = passes
            .iter()
            .map(|p| {
                let source = p.effect.as_deref()?;
                let (xy, full) = p.grid?;
                let params = xy.map(f32::from_bits);
                let src = shader(source, DepthInput::None, 0, 0, ShaderTextureKinds::PLANAR);
                PointEffect::parse_neighborhood(&src, params)
                    .map(|p| if full { p.full_strength() } else { p })
                    .inspect_err(|error| {
                        if trace {
                            eprintln!("xrs-boundary {error}");
                        }
                    })
                    .ok()
            })
            .collect();
        for c in [Choice::Tile, Choice::Raster] {
            if (c == Choice::Tile && policy == Policy::Raster)
                || (c == Choice::Raster && policy == Policy::Tile)
            {
                continue;
            }
            let variant = link_variant(
                device,
                passes,
                &parts,
                &options[0]
                    .as_ref()
                    .ok_or("missing base schedule")?
                    .compiled
                    .schedule,
                c,
                c == Choice::Raster && matches!(policy, Policy::Tune | Policy::Auto),
                trace,
            )
            .inspect_err(|error| {
                if trace {
                    eprintln!("xrs-{c:?} fallback: {error}");
                }
            })
            .ok();
            options[c.index()] = variant.flatten();
        }
        Ok(Self { options })
    }
    fn initial(&self, textures: &[TextureClass]) -> (Choice, xrg_plans::graph::cost::Work) {
        use xrg_plans::graph::cost::{Route, Work};
        let Some(tile) = &self.options[Choice::Tile.index()] else {
            return (Choice::Raster, Work::default());
        };
        let mut work = Work {
            partial: self.options[Choice::Raster.index()]
                .as_ref()
                .is_some_and(|r| r.compiled.schedule.tasks > tile.compiled.schedule.tasks),
            replay: tile.work,
            ..Work::default()
        };
        for (&i, p) in tile.compiled.programs.iter() {
            if let KernelProgram::Dispatch {
                group,
                shared_bytes,
                ..
            } = &p.program
            {
                work.add(tile.device, textures[i].0, *group, *shared_bytes);
            }
        }
        let route = match tile.device.initial(work) {
            Route::Fragment => Choice::Raster,
            Route::Compute => Choice::Tile,
            Route::Split => Choice::Split,
        };
        (route, work)
    }
    pub fn pipelines(&self) -> u64 {
        self.options
            .iter()
            .flatten()
            .map(|v| v.compiled.programs.len() as u64)
            .sum()
    }
}

#[derive(Default)]
pub(super) struct Feedback {
    // Extra storage-capable outputs needed only while comparing variants.
    pub(super) calibration_slots: usize,
    meter: Meter,
    selector: Selector<(u64, u64), Choice>,
    prior: xrg_plans::graph::cost::Prior,
    cache: Option<xrs_profile::Cache>,
    opened: bool,
    #[cfg(test)]
    pub restored: usize,
    #[cfg(test)]
    pub selected: Option<usize>,
    #[cfg(test)]
    pub decisions: usize,
}
impl Feedback {
    #[cfg(test)]
    pub fn set_cache(&mut self, cache: Option<xrs_profile::Cache>) {
        self.cache = cache;
        self.opened = true;
    }
    pub fn new() -> Self {
        Self {
            selector: Selector::screened(),
            ..Default::default()
        }
    }
    pub fn select(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        variants: &Variants,
        textures: &[TextureClass],
        policy: Policy,
        serial: u64,
        budget: u64,
        trace: bool,
    ) -> Option<(Compiled, Option<Probe>)> {
        self.calibration_slots = 0;
        if policy == Policy::Point {
            return Some((variants.options[0].as_ref()?.compiled.clone(), None));
        }
        let key = (serial, signature(textures));
        let (initial, work) = variants.initial(textures);
        self.meter.poll(device, |id, ns| {
            if let Some(report) = self.selector.complete(id, ns) {
                // A delayed result for a previous viewport is valid only
                // for its exact selector entry, never this work class.
                if key == report.key && work.dispatches > 0 {
                    self.prior.learn(
                        work.partial,
                        work.traffic,
                        report.selected.index(),
                        report.medians_ns,
                    );
                }
                if trace {
                    eprintln!("xrs-effects {report:?}");
                }
                if let Some(cache) = &mut self.cache
                    && let Some((winner, ns)) = self.selector.stable(report.key)
                {
                    cache.store(report.key, [winner.index() as u64, ns, 0, 0]);
                }
                #[cfg(test)]
                {
                    self.decisions += 1;
                }
            }
        });
        let max = device.limits().max_compute_workgroups_per_dimension;
        let cost = variants.options.each_ref().map(|v| {
            v.as_ref().and_then(|v| {
                for (&i, p) in v.compiled.programs.iter() {
                    if let KernelProgram::Dispatch { group, .. } = &p.program {
                        if textures[i]
                            .0
                            .iter()
                            .zip(group)
                            .any(|(&n, &w)| n.div_ceil(w) > max)
                        {
                            return None;
                        }
                    }
                }
                Some(v.bytes(textures))
            })
        });
        // A budget is a preference: the smallest valid plan still draws
        // when the required output alone exceeds the requested size.
        let floor = cost.iter().flatten().min().copied()?;
        let allowed = |c: Choice| cost[c.index()].is_some_and(|x| x <= budget.max(floor));
        let seed = match policy {
            Policy::Point => Choice::Split,
            Policy::Tile => Choice::Tile,
            Policy::Raster => Choice::Raster,
            Policy::Tune if work.dispatches > 0 => self
                .prior
                .seed(work.partial, work.traffic)
                .and_then(|i| Choice::ALL.get(i).copied())
                .filter(|&c| allowed(c))
                .unwrap_or(initial),
            _ => initial,
        };
        let selected = [seed, Choice::Tile, Choice::Raster, Choice::Split]
            .into_iter()
            .find(|&c| allowed(c))?;
        let mut probe = None;
        let mut choice = selected;
        if policy == Policy::Tune
            && device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
            && Choice::ALL.into_iter().all(allowed)
            && variants
                .options
                .iter()
                .flatten()
                .all(|v| v.compiled.schedule.tasks <= 8)
        {
            if !self.opened {
                self.opened = true;
                self.cache = std::env::var_os("XRACK_XRG_PROFILE_CACHE").and_then(|dir| {
                    xrs_profile::Cache::open(dir.into(), device, "effects", true, "halo-v3")
                });
            }
            if self.selector.winner(key).is_none()
                && let Some(cache) = &mut self.cache
            {
                if !cache.ready() {
                    return Some((
                        variants.options[selected.index()]
                            .as_ref()?
                            .compiled
                            .clone(),
                        None,
                    ));
                }
                if let Some([idx, baseline, 0, 0]) = cache.lookup(key)
                    && let Ok(idx) = usize::try_from(idx)
                    && let Some(&saved) = Choice::ALL.get(idx)
                    && self.selector.restore(key, saved, baseline)
                {
                    if trace {
                        eprintln!("xrs-effects-restore {key:?} {saved:?}");
                    }
                    #[cfg(test)]
                    {
                        self.restored += 1;
                    }
                }
            }
            let candidate = self.selector.choose(key, seed, self.meter.available());
            if self.selector.stable(key).is_none() {
                // Without room for both types of attachment, switching paths
                // may evict the other path's storage textures every frame.
                // The byte budget still applies, even during calibration.
                let slots = variants
                    .options
                    .iter()
                    .flatten()
                    .map(|v| v.compiled.schedule.slots)
                    .max()
                    .unwrap_or(0);
                let writes = variants.options[Choice::Tile.index()]
                    .as_ref()?
                    .compiled
                    .programs
                    .values()
                    .filter(|p| p.fragment().is_none())
                    .count();
                self.calibration_slots = slots + writes;
            }
            choice = candidate.path;
            if let Some(ticket) = candidate.ticket {
                let count = variants.options[choice.index()]
                    .as_ref()?
                    .compiled
                    .schedule
                    .tasks;
                probe = self
                    .meter
                    .begin(device, queue.get_timestamp_period(), ticket, count);
                if probe.is_none() {
                    self.selector.complete(ticket, None);
                }
            }
        }
        #[cfg(test)]
        {
            self.selected = Some(choice.index());
        }
        let result = variants.options[choice.index()].as_ref()?;
        if trace {
            eprintln!(
                "xrs-choice serial={serial} {choice:?} draws={} bytes={:?} budget={budget}",
                result.compiled.schedule.tasks,
                cost[choice.index()]
            );
        }
        Some((result.compiled.clone(), probe))
    }
}
