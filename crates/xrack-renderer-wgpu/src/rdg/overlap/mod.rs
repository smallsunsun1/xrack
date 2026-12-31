//! Independent private producers overlap a graphics prefix. Each output
//! joins at its earliest consumer. Record everything before submission.
use super::*;
use xrack_painter::renderer::programs::DevicePrograms;
pub(super) mod automatic;
mod clock;
mod commands;
mod direct;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(in crate::rdg) mod image;
mod intervals;
#[cfg(not(target_family = "wasm"))]
mod recording;
use clock::{Pending, Tracked};
pub use clock::{QueueMeasurement, QueueTiming};
pub use commands::QueueCommand;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(super) use commands::Reporter;
use intervals::Interval;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod lanes;
mod replay;
mod routes;
pub use replay::GraphReplay;
pub(super) mod schedule;
mod sessions;
mod tuning;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(super) use lanes::{Join, NativeBatch};
pub(super) use routes::Routes;
pub(super) use sessions::Sessions;
use tuning::Probe as ScheduleProbe;
pub use tuning::ScheduleFeedback;
#[cfg(test)]
mod tests;
use std::sync::mpsc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QueuePolicy {
    /// Compare legal paths with complete GPU intervals, including the join.
    #[default]
    Auto,
    /// Keep the producer on the primary queue. Request timing when available.
    Serial,
    /// Prefer the second queue, falling back if the device or slot is unavailable.
    Overlap,
    /// Submit independent graphics first, then issue compute before its consumer.
    GraphicsFirst,
}

#[derive(Clone, Copy, Debug)]
pub struct QueueSample {
    pub policy: QueuePolicy,
    pub independent: bool,
    pub gpu_ns: u64,
    pub compute_ns: u64,
    pub graphics_ns: u64,
    /// Intersection of timestamp intervals. Includes any GPU stalls.
    pub overlap_ns: u64,
    /// All ranges are relative to this submission's earliest GPU timestamp.
    pub compute_range: [u64; 2],
    pub graphics_range: [u64; 2],
    /// Includes intervening work, copy and synchronization. Not a wait counter.
    pub join_range: [u64; 2],
}

#[derive(Clone, Copy)]
pub struct ProducerSpec<'a> {
    pub pass: usize,
    pub wgsl: &'a str,
    pub grid: Grid,
}
struct Prepared {
    pass: usize,
    group: Option<wgpu::BindGroup>,
    inputs: Vec<Resource>,
    in_place: bool,
    pipeline: Option<wgpu::ComputePipeline>,
    grid: Grid,
    output: Resource,
}
impl Prepared {
    fn record(
        &self,
        arena: &Arena,
        encoder: &mut wgpu::CommandEncoder,
        label: &str,
    ) -> Result<(), String> {
        if !self.in_place {
            encoder.clear_buffer(
                arena.buffer(self.output)?,
                arena.offset(self.output),
                Some(arena.byte_count(self.output)?),
            );
        }
        let group = self.group.as_ref().ok_or("missing primary binding")?;
        dispatches(
            encoder,
            label,
            [Dispatch {
                pipeline: self.pipeline.as_ref().ok_or("missing storage pipeline")?,
                groups: std::slice::from_ref(group),
                grid: match self.grid {
                    Grid::Direct(n) => n,
                    _ => return Err("indirect work requires a reflected dispatch".into()),
                },
            }],
        );
        Ok(())
    }
    fn bind(&mut self, device: &wgpu::Device, arena: &Arena) -> Result<(), String> {
        if self.group.is_none()
            && let Some(pipeline) = &self.pipeline
        {
            let entries = std::iter::once(self.output)
                .chain(self.inputs.iter().copied())
                .enumerate()
                .map(|(i, id)| {
                    Ok(wgpu::BindGroupEntry {
                        binding: i as u32,
                        resource: arena.shader_binding(id)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            self.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RDG serial storage"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            }));
        }
        Ok(())
    }
}
/// An executable split of a validated graph. Binding zero is a writable
/// array<u32>. Additional bindings follow the declared StorageRead order.
/// A private snapshot is copied at the fork. The callback records all tasks
/// except the producer and an optional executor-owned storage draw.
pub struct OverlapArena {
    tuning: Option<tuning::Participant>,
    budget: GraphBudget,
    frames: BTreeMap<Resource, Option<std::sync::Arc<()>>>,
    draws: BTreeMap<usize, direct::Draw>,
    transfers: BTreeMap<usize, pixels::Copy>,
    direct: bool,
    #[cfg(test)]
    pub(super) bridge: bool,
    #[cfg(test)]
    separate: bool,
    arena: Arena,
    lane: ComputeLane,
    timeline: Option<std::sync::Arc<heap::Ownership>>,
    replay: Option<heap::Replay>,
    heap_report: HeapReport,
    io: transfer::Transfers,
    programs: managed::Programs,
    #[cfg(not(target_family = "wasm"))]
    recorder: recording::Recorder,
    ranges: usize,
    individual: bool,
    readback: Option<Readback>,
    intervals: Vec<Interval>,
    primary: BTreeMap<usize, Prepared>,
    details: Vec<QueueSample>,
    signature: u64,
    ephemeral: bool,
    serial_lease: Option<Box<sessions::Lease>>,
    skipped_setup: bool,
    trial: crate::specialization::QueueTrial,
    queries: Option<crate::viewport_gpu_timing::QueryPages>,
    pending: Option<Tracked>,
    submitted_timing: Option<QueueTiming>,
    last: Option<QueueSample>,
    used: bool,
    timed: bool,
    private_bytes: u64,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    initialize: Vec<wgpu::Buffer>,
}

pub(super) enum Backing<'a> {
    Replace(Arena),
    Shared(&'a Arena),
    Retained { tune: bool },
}

impl OverlapArena {
    /// Encode inside a viewport without taking ownership of the caller's
    /// encoder or submitting an early queue. Registered operations share
    /// the primary executor with ordinary standalone graphs.
    pub(in crate::rdg) fn release_inline(&mut self, id: Resource) {
        self.programs.invalidate(&self.arena, id);
        self.arena.release_image(id);
    }
    pub(in crate::rdg) fn bind_inline(&mut self) -> Result<(), String> {
        if self.io.sizes().1 != 0 || self.timeline.is_some() || self.independent() {
            return Err(
                "an inline feature cannot submit, read back or own an independent heap".into(),
            );
        }
        let device = &self.lane.device;
        for job in self.primary.values_mut() {
            job.bind(device, &self.arena)?;
        }
        for draw in self.draws.values_mut() {
            draw.bind(device, &self.arena)?;
        }
        self.programs.bind(&self.arena, false)?;
        self.io.begin(device)?;
        Ok(())
    }

    pub(crate) fn inline_pass(
        &self,
        pos: usize,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<Option<Bindings<'_>>, String> {
        let arena = &self.arena;
        let p = arena.plan().passes.get(pos).ok_or("invalid feature pass")?;
        let b = arena.begin_inline(p, encoder)?;
        if self.programs.has(p.index) {
            self.programs
                .record(arena, p, false, false, &self.io, encoder)?;
        } else if self.io.has(p.index) {
            self.io.record(p, b, encoder, None, false, false)?;
        } else if let Some(job) = self.primary.get(&p.index) {
            job.record(arena, encoder, &p.name)?;
        } else if let Some(draw) = self.draws.get(&p.index) {
            draw.record(encoder, false)?;
        } else if let Some(copy) = self.transfers.get(&p.index) {
            copy.record(arena, encoder, None)?;
        } else if arena.tasks[p.index].program.is_none() {
            return Ok(Some(b));
        } else {
            return Err(format!("missing feature command for {}", p.name));
        }
        Ok(None)
    }

    /// Compile once. Only fully registered graphs can retain a native
    /// placement recipe because the executor owns all alias transitions.
    pub(super) fn compile(
        lane: &ComputeLane,
        graph: &FrameGraph,
        budget: GraphBudget,
        one_shot: Option<QueuePolicy>,
    ) -> Result<Self, String> {
        let optimize = crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
        let graph = graph.lower(&lane.device, optimize)?;
        let staging = if one_shot == Some(QueuePolicy::Serial) {
            0
        } else {
            budget.compute
        };
        let build = |staging| {
            let budget = GraphBudget {
                compute: staging,
                ..budget
            };
            let tune = one_shot.is_none_or(|p| p == QueuePolicy::Auto)
                && lane.device.features().contains(
                    wgpu::Features::TIMESTAMP_QUERY
                        | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
                );
            let (mut selection, study) = lane.routes.choose(
                &graph,
                routes::Options {
                    budget,
                    independent: lane.independent(),
                    optimize,
                },
                tune,
            )?;
            let participant = study.and_then(|s| {
                let (participant, bound) =
                    tuning::Participant::prepare(s, &graph, lane, one_shot.is_some())?;
                selection = bound;
                Some(participant)
            });
            let sealed = one_shot.is_none()
                && optimize
                && selection
                    .plan
                    .passes
                    .iter()
                    .all(|p| graph.tasks[p.index].program.is_some());
            let mut exec = Self::prepare(
                lane.clone(),
                sealed.then_some(Backing::Retained {
                    tune: participant.is_some(),
                }),
                &graph,
                selection,
                budget,
                one_shot.map(|policy| {
                    if participant
                        .as_ref()
                        .is_some_and(tuning::Participant::probing)
                    {
                        QueuePolicy::Overlap
                    } else {
                        policy
                    }
                }),
            )?;
            if exec.can_compare() {
                exec.tuning = participant;
            }
            Ok(exec)
        };
        match build(staging) {
            // A multi-queue lifetime can exclude a physical alias. With a
            // hard cap, try the serial allocation before failing the frame.
            Err(error)
                if (budget.transient.is_some() || budget.total.is_some())
                    && staging != 0
                    && lane.independent() =>
            {
                event(|| serde_json::json!({"type":"queue_fallback","reason":error}));
                let primary =
                    build(0).map_err(|serial| format!("{error} (primary retry: {serial})"))?;
                if let Some(total) = budget.total {
                    let left = total.saturating_sub(primary.allocation().total());
                    if left > 0 && left < staging {
                        drop(primary);
                        return build(left).or_else(|_| build(0));
                    }
                }
                Ok(primary)
            }
            result => result,
        }
    }
    pub fn heap_report(&self) -> &HeapReport {
        &self.heap_report
    }
    pub(super) fn prepare(
        lane: ComputeLane,
        prior: Option<Backing<'_>>,
        graph: &FrameGraph,
        selection: automatic::Selection<'_>,
        budget: GraphBudget,
        placement: Option<QueuePolicy>,
    ) -> Result<Self, String> {
        let automatic::Selection {
            plan: schedule,
            async_kernels,
            primary,
        } = selection;
        let programs = async_kernels.as_slice();
        let primary = primary.as_slice();
        let staging_limit = budget.compute;
        let plan = &schedule;
        let count = programs.len();
        if count > 0 && count >= plan.passes.len() {
            return Err("missing producer batch or consumer".into());
        }
        let mut compiled = Vec::with_capacity(count);
        let mut regions = schedule::Fork::windows(graph, plan, programs)?;
        let scratch = schedule::Scratch::new(graph, &regions)?;
        // Explicit producer lists may request a wider fork than fits. Only
        // charge the scratch when the native lane can actually be prepared.
        let native = !programs.is_empty() && staging_limit != 0 && scratch.bytes <= staging_limit;
        let io = transfer::Transfers::new(&lane.device, graph, plan)?;
        let (up, down) = io.sizes();
        let available = budget.remaining(up, down, if native { scratch.bytes } else { 0 })?;
        let mut copies = Vec::new();
        let prefix = regions.iter().enumerate().flat_map(|(i, r)| {
            plan.passes[r.start..r.end]
                .iter()
                .map(move |p| (Some(i), p.index))
        });
        let jobs = prefix.chain(primary.iter().map(|p| (None, p.pass)));
        let mut catalog = programs
            .iter()
            .chain(primary)
            .map(|p| (p.pass, (p, None)))
            .collect::<BTreeMap<_, _>>();
        if catalog.len() != programs.len() + primary.len() {
            return Err("duplicate compute kernel".into());
        }
        if !catalog.is_empty() {
            for (position, pass) in plan.passes.iter().enumerate() {
                if let Some((_, slot)) = catalog.get_mut(&pass.index) {
                    *slot = Some(position);
                }
            }
        }
        for (which, id) in jobs {
            let (spec, position) = *catalog.get(&id).ok_or("missing compiled kernel")?;
            let position = position.ok_or("managed kernel was culled")?;
            let offload = which.is_some();
            let task = &graph.tasks[id];
            let dst = task
                .uses
                .iter()
                .find(|u| u.access.writes())
                .ok_or("missing compute output")?;
            let output = dst.resource;
            let in_place = dst.access == Access::StorageReadWrite;
            if matches!(task.program, Some(Program::Shader(_))) {
                if !offload || task.kernel() != Some((spec.wgsl, spec.grid)) || task.keep {
                    return Err("invalid typed producer".into());
                }
                copies.extend(
                    task.uses
                        .iter()
                        .filter(|u| !graph.resources[u.resource.0].imported)
                        .map(|u| u.resource),
                );
                compiled.push((which, *spec, position, output, in_place, Vec::new()));
                continue;
            }
            let inputs = task
                .uses
                .iter()
                .filter(|u| u.access == Access::StorageRead)
                .map(|u| u.resource)
                .collect::<Vec<_>>();
            if task.uses.len() != 1 + inputs.len()
                || (offload && task.keep)
                || task.uses.iter().any(|u| {
                    let desc = &graph.resources[u.resource.0];
                    desc.sized_binding
                        || !matches!(desc.kind, Kind::Buffer { .. })
                        || u.range.start != 0
                        || !matches!(u.range.end,n if n==u64::MAX||n==desc.kind.units())
                })
                || graph.resources[output.0].imported
                || graph.resources[output.0].sized_binding
            {
                return Err("expected an independent private producer".into());
            }
            copies.push(output);
            if offload {
                copies.extend(
                    inputs
                        .iter()
                        .filter(|id| !graph.resources[id.0].imported)
                        .copied(),
                );
            }
            compiled.push((which, *spec, position, output, in_place, inputs));
        }
        if matches!(
            prior,
            Some(Backing::Retained { tune: true }) | Some(Backing::Shared(_))
        ) {
            // Include future snapshot and return paths now. They cannot
            // change a retained texture's usage flags after the first draw.
            for p in &plan.passes {
                let task = &graph.tasks[p.index];
                if task.kernel().is_some() {
                    copies.extend(task.uses.iter().filter_map(|u| {
                        (!graph.resources[u.resource.0].imported).then_some(u.resource)
                    }));
                }
            }
            copies.sort_unstable();
            copies.dedup();
        }
        let shared = match &prior {
            Some(Backing::Shared(old)) => Some(*old),
            _ => None,
        };
        let reuse = shared.and_then(|old| old.rebind_schedule(schedule.clone(), &copies).ok());
        let sealed = matches!(prior, Some(Backing::Retained { .. }))
            || placement.is_some()
            || (shared.is_some() && reuse.is_none());
        let (arena, timeline, heap_report) = if sealed {
            let (mut arena, timeline, report) =
                heap::managed(&lane, graph, schedule, &copies, available)?;
            if let Some(previous) = shared {
                arena.preserve_visible(previous)?;
            }
            (arena, timeline, report)
        } else {
            if available.is_some_and(|cap| schedule.allocated_bytes > cap) {
                return Err(format!(
                    "transient payload requires {} bytes",
                    schedule.allocated_bytes
                ));
            }
            let arena = match prior {
                Some(Backing::Shared(_)) => reuse.ok_or("missing retained schedule")?,
                Some(Backing::Replace(mut previous)) => {
                    previous.replace_with_copy(graph, schedule, &copies)?;
                    previous
                }
                Some(Backing::Retained { .. }) | None => Arena::allocate_images(
                    &lane.device,
                    graph,
                    schedule,
                    &copies,
                    BTreeMap::new(),
                    &[],
                )?,
            };
            let total_bytes = arena.plan().allocated_bytes;
            (
                arena,
                None,
                HeapReport {
                    total_bytes,
                    ..Default::default()
                },
            )
        };
        let plan = arena.plan();
        if timeline.is_some() {
            // The image read may carry a release marker. Keep that copy on
            // its scheduled boundary and fork from the populated row buffer.
            for interval in &mut regions {
                interval.image_sources.clear();
            }
        }
        let d = &lane.device;
        let timed = d.features().contains(
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
        );
        let mut local = BTreeMap::new();
        let starts = regions
            .iter()
            .enumerate()
            .map(|(i, r)| if i == 0 { 0 } else { r.upload_at() })
            .chain(std::iter::once(plan.passes.len()))
            .collect::<Vec<_>>();
        let (signature, complete) = automatic::identity(graph, plan, programs, primary);
        let signature = crate::scene3d::xrs_profile::hash((
            signature,
            lane.vulkan_families(),
            &starts,
            &scratch.kinds,
            heap_report.total_bytes,
            heap_report.switches.len(),
            heap_report.buffers.len(),
            "reflected queue consumers v4",
        ));

        let serial_lease = if native && complete && placement == Some(QueuePolicy::Auto) {
            lane.sessions.serial(signature)
        } else {
            None
        };
        let skipped_setup = serial_lease.is_some();
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let physical =
            lanes::storage(&lane, &scratch, !skipped_setup && native).unwrap_or_else(|error| {
                event(|| serde_json::json!({"type":"queue_fallback","reason":error}));
                tracing::warn!(%error,"using serial storage for compute kernels");
                Vec::new()
            });
        let mut intervals = regions
            .into_iter()
            .enumerate()
            .map(|(i, region)| {
                let mapping = scratch.slots[i].clone();
                #[cfg(all(
                    target_arch = "x86_64",
                    any(target_os = "windows", target_os = "linux")
                ))]
                let private = if physical.is_empty() {
                    BTreeMap::new()
                } else {
                    region
                        .slots
                        .iter()
                        .map(|(&r, &j)| (r, physical[mapping[j]].clone()))
                        .collect()
                };
                Ok(Interval {
                    #[cfg(all(
                        target_arch = "x86_64",
                        any(target_os = "windows", target_os = "linux")
                    ))]
                    checks: lanes::ArgumentChecks::new(d, &private, &region)?,
                    #[cfg(all(
                        target_arch = "x86_64",
                        any(target_os = "windows", target_os = "linux")
                    ))]
                    images: if private.is_empty() {
                        image::Images::default()
                    } else {
                        image::Images::plan(&lane, &region, plan)
                    },
                    range: starts[i]..starts[i + 1],
                    cut: region.window(plan),
                    region,
                    mapping,
                    producers: Vec::new(),
                    #[cfg(all(
                        target_arch = "x86_64",
                        any(target_os = "windows", target_os = "linux")
                    ))]
                    slots: lanes::Slots::default(),
                    #[cfg(all(
                        target_arch = "x86_64",
                        any(target_os = "windows", target_os = "linux")
                    ))]
                    private,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        for (which, spec, position, output, in_place, inputs) in compiled {
            let mut _code = None;
            let task = &graph.tasks[spec.pass];
            let pipeline = if matches!(task.program, Some(Program::Shader(_))) {
                None
            } else {
                let sizes = inputs
                    .iter()
                    .map(|id| graph.resources[id.0].kind.bytes())
                    .collect::<Vec<_>>();
                let Grid::Direct(groups) = spec.grid else {
                    return Err("indirect work requires declared arguments".into());
                };
                _code = Some(
                    lane.compile(
                        plan,
                        &plan.passes[position],
                        spec.wgsl,
                        groups,
                        in_place,
                        &sizes,
                    )?
                    .1,
                );
                let module = d.cached_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("RDG producer"),
                    source: wgpu::ShaderSource::Wgsl(spec.wgsl.into()),
                });
                let pipeline = d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("RDG producer"),
                    layout: None,
                    module: &module,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    cache: None,
                });

                Some(pipeline)
            };
            let prepared = Prepared {
                pass: spec.pass,
                pipeline,
                group: None,
                inputs,
                in_place,
                grid: spec.grid,
                output,
            };
            if let Some(which) = which {
                let interval = &mut intervals[which];
                #[cfg(all(
                    target_arch = "x86_64",
                    any(target_os = "windows", target_os = "linux")
                ))]
                if !interval.private.is_empty()
                    && interval.slots.len() == interval.producers.len()
                    && let Err(error) =
                        interval.add_kernel(&lane, &prepared, task, _code.as_deref(), timed)
                {
                    event(
                        || serde_json::json!({"type":"queue_fallback","pass":spec.pass,"reason":error}),
                    );
                    tracing::warn!(%error,"using serial producer batch");
                    interval.private.clear();
                    interval.slots = lanes::Slots::default();
                }
                interval.producers.push(prepared);
            } else {
                local.insert(spec.pass, prepared);
            }
        }
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if intervals.iter().any(|r| r.slots.len() != r.producers.len()) {
            for r in &mut intervals {
                r.private.clear();
                r.checks = None;
                r.slots = lanes::Slots::default();
            }
        }
        let mut cuts = BTreeSet::new();
        if let Some(t) = &timeline {
            cuts.extend(t.cuts());
        }
        for interval in &intervals {
            cuts.extend([
                interval.range.start,
                interval.region.start,
                interval.region.end,
            ]);
            cuts.extend(interval.region.joins.iter().map(|v| v.0));
        }
        let programs = managed::Programs::new(
            &arena,
            &cuts,
            crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native,
            &heap_report,
        )?;
        let replay =
            (placement.is_none() && timeline.is_some()).then(|| heap::Replay::new(graph, &arena));
        let mut executor = Self {
            tuning: None,
            budget,
            replay,
            timeline,
            heap_report,
            #[cfg(not(target_family = "wasm"))]
            recorder: recording::Recorder::new(&arena, &intervals, &programs, signature),
            programs,
            ranges: 0,
            individual: false,
            io,
            readback: None,
            frames: BTreeMap::new(),
            draws: BTreeMap::new(),
            transfers: BTreeMap::new(),
            direct: false,
            #[cfg(test)]
            bridge: false,
            #[cfg(test)]
            separate: false,
            arena,
            lane,
            intervals,
            primary: local,
            details: Vec::new(),
            signature,
            ephemeral: placement.is_some() && complete,
            serial_lease,
            skipped_setup,
            trial: crate::specialization::QueueTrial::new(),
            queries: None,
            pending: None,
            submitted_timing: None,
            last: None,
            used: false,
            timed,
            private_bytes: 0,
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            initialize: Vec::new(),
        };
        if executor.independent() {
            executor.private_bytes = scratch.bytes;
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            if executor.lane.sharing_lane().is_none() {
                executor.initialize = physical
                    .into_iter()
                    .filter_map(|item| match item {
                        Physical::Buffer(b) => Some(b),
                        _ => None,
                    })
                    .collect();
            }
        }
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if executor.independent() {
            for interval in &executor.intervals {
                let fork = &interval.region;
                for (&id, &pass) in &fork.uploads {
                    let target = interval
                        .private
                        .get(&id)
                        .ok_or("missing private upload target")?;
                    executor.io.forward(pass, target, 0)?;
                }
                if fork.direct.is_empty() {
                    continue;
                }
                for p in &executor.arena.plan().passes[fork.end..interval.range.end] {
                    let shader = executor.programs.has(p.index);
                    if !shader && !executor.io.has(p.index) {
                        continue;
                    }
                    for (operand, u) in p.uses.iter().enumerate() {
                        if let Some(key) = fork.direct_view(u) {
                            let span = &fork.slices[&key].span;
                            if span.start > u.range.start || span.end < u.range.end {
                                continue;
                            }
                            let source = interval
                                .private
                                .get(&key)
                                .ok_or("missing forwarded result")?;
                            if shader {
                                executor.programs.forward(
                                    p.index,
                                    operand,
                                    source,
                                    u.range.start - span.start,
                                )?;
                            } else {
                                executor
                                    .io
                                    .forward(p.index, source, u.range.start - span.start)?;
                            }
                        }
                    }
                }
            }
        }
        for (position, p) in executor.arena.plan().passes.iter().enumerate() {
            if let Some(Program::StorageDraw(shader)) = &graph.tasks[p.index].program {
                let draw = direct::Draw::prepare(&executor, graph, position, shader)?;
                executor.draws.insert(p.index, draw);
            } else if let Some(copy) = pixels::Copy::from(p, &graph.tasks[p.index]) {
                executor.transfers.insert(p.index, copy);
            }
        }
        if complete && !executor.ephemeral {
            executor.set_workload(());
        }
        Ok(executor)
    }
    /// Replace a live upload without invalidating the compiled layout.
    pub fn update_upload(
        &mut self,
        pass: usize,
        data: impl Into<std::sync::Arc<[u8]>>,
    ) -> Result<(), String> {
        self.io.update(pass, data.into())
    }

    /// Total GPU staging bytes for uploads and readbacks, including row pitch.
    pub fn transfer_storage(&self) -> (u64, u64) {
        // Includes only live staging work.
        self.io.sizes()
    }

    /// Take the last successful submission's readbacks before reusing the graph.
    pub fn take_readback(&mut self) -> Option<Readback> {
        self.readback.take()
    }

    /// Physical shader groups after attachment and queue checks.
    pub fn shader_batches(&self) -> BatchStats {
        if self.individual {
            return self.programs.individual_stats();
        }
        self.programs.stats()
    }
    pub fn recording_ranges(&self) -> usize {
        self.ranges
    }
    pub fn arena(&self) -> &Arena {
        &self.arena
    }
    pub fn import_buffer(&mut self, id: Resource, b: &wgpu::Buffer) -> Result<(), String> {
        self.arena.import_buffer(id, b)?;
        self.programs.invalidate(&self.arena, id);
        for draw in self.draws.values_mut() {
            draw.invalidate(id);
        }
        for p in self
            .intervals
            .iter_mut()
            .flat_map(|w| &mut w.producers)
            .chain(self.primary.values_mut())
        {
            if p.inputs.contains(&id) {
                p.group = None;
            }
        }
        Ok(())
    }
    pub fn import_texture(&mut self, id: Resource, t: &wgpu::Texture) -> Result<(), String> {
        self.arena.import_texture(id, t)?;
        self.programs.invalidate(&self.arena, id);
        self.frames.remove(&id);
        for draw in self.draws.values_mut() {
            draw.invalidate(id);
        }
        Ok(())
    }
    /// Borrow a rendered image for the next successful submission. A
    /// viewport lease remains alive until the queue retires, even when the
    /// caller immediately drops its frame. Keep a caller-owned fallback
    /// texture unchanged until the submission is queued.
    pub fn import_frame(
        &mut self,
        id: Resource,
        frame: &crate::OffscreenFrame,
    ) -> Result<(), String> {
        self.arena.plan().check_frame_input(id)?;
        self.import_texture(id, frame.texture())?;
        self.frames.insert(id, frame._reader.clone());
        Ok(())
    }

    fn retire_frames(&mut self) {
        if self.frames.is_empty() {
            return;
        }
        let frames = std::mem::take(&mut self.frames);
        for &id in frames.keys() {
            self.arena.release_image(id);
            self.programs.invalidate(&self.arena, id);
            for draw in self.draws.values_mut() {
                draw.invalidate(id);
            }
        }
        if frames.values().any(Option::is_some) {
            self.lane.queue.on_submitted_work_done(move || drop(frames));
        }
    }
    pub fn independent(&self) -> bool {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        {
            self.intervals.iter().all(|r| r.slots.len() != 0)
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        {
            false
        }
    }
    /// (Pass before which publication is required, producer count).
    /// Publication may precede the first reader when scratch is reused.
    pub fn join_points(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.intervals
            .iter()
            .flat_map(|r| &r.region.joins)
            .filter_map(|(pos, slots)| {
                self.arena
                    .plan()
                    .passes
                    .get(*pos)
                    .map(|p| (p.index, slots.len()))
            })
    }
    /// Producers whose first external consumer is outside the graph.
    pub fn terminal_producers(&self) -> impl Iterator<Item = usize> + '_ {
        let passes = &self.arena.plan().passes;
        self.intervals.iter().flat_map(move |r| {
            r.region
                .joins
                .iter()
                .filter(move |(at, _)| *at == passes.len())
                .flat_map(move |(_, jobs)| {
                    jobs.iter().map(move |&i| passes[r.region.start + i].index)
                })
        })
    }
    pub fn compute_candidates(&self) -> impl Iterator<Item = usize> + '_ {
        self.intervals
            .iter()
            .flat_map(|r| &r.producers)
            .map(|p| p.pass)
    }
    pub fn primary_kernels(&self) -> impl Iterator<Item = usize> + '_ {
        self.primary.keys().copied()
    }
    pub fn fork_after(&self) -> Option<usize> {
        self.forks().next().flatten()
    }
    /// The pass immediately before each fork, or None for a graph root.
    pub fn forks(&self) -> impl Iterator<Item = Option<usize>> + '_ {
        self.intervals
            .iter()
            .filter(|r| !r.producers.is_empty())
            .map(|r| {
                r.region
                    .start
                    .checked_sub(1)
                    .map(|i| self.arena.plan().passes[i].index)
            })
    }
    /// Per-fork time ranges relative to the first timestamp in the submission.
    pub fn interval_samples(&self) -> &[QueueSample] {
        &self.details
    }
    /// Input snapshots and primary copies for the selected independent path.
    /// A direct consumer reads private storage without an output copy.
    pub fn transfer_bytes(&self) -> (u64, u64) {
        if !self.independent() {
            return (0, 0);
        }
        self.intervals.iter().fold((0u64, 0u64), |(up, down), r| {
            (
                up.saturating_add(r.region.upload_bytes),
                down.saturating_add(r.region.return_bytes - r.region.direct_bytes),
            )
        })
    }
    pub fn private_bytes(&self) -> u64 {
        self.private_bytes
    }
    pub fn used_independent(&self) -> bool {
        self.used
    }
    /// Whether the last submission read the producer in place, without
    /// transferring its contents into the ordinary arena allocation.
    pub fn used_direct(&self) -> bool {
        self.direct
    }
    /// Include the cost and implementation revision of externally recorded
    /// callbacks in the profile. Managed programs already include their WGSL,
    /// bindings, device limits, graph shape and selected queue assignments.
    /// Changing this key discards outstanding timing tickets from the old work.
    pub fn set_workload(&mut self, work: impl std::hash::Hash) {
        self.select_workload(work, true);
    }
    fn select_workload(&mut self, work: impl std::hash::Hash, manual: bool) {
        if self.can_compare() && self.trial.select(&self.lane.device, self.signature, work) {
            if manual {
                self.tuning = None;
            }
            self.pending = None;
            self.queries = None;
            self.last = None;
            self.details.clear();
        }
    }

    fn policy_info<T>(&self, read: impl Fn(&crate::specialization::QueueTrial) -> T) -> T {
        self.tuning
            .as_ref()
            .and_then(|p| p.joint(&read))
            .unwrap_or_else(|| read(&self.trial))
    }
    /// GPU observations share the renderer specialization feedback schema.
    pub fn feedback(&self) -> crate::specialization::Feedback {
        let size = self
            .arena
            .plan()
            .resources
            .iter()
            .flatten()
            .filter_map(|r| match r.kind {
                Kind::Image { size, .. } | Kind::Attachment { size, .. } => Some(size),
                _ => None,
            })
            .max_by_key(|size| u64::from(size[0]) * u64::from(size[1]))
            .unwrap_or([0; 2]);
        self.policy_info(|t| t.feedback(self.signature, size, self.can_compare()))
    }

    /// Median GPU duration for serial, compute-first and graphics-first,
    /// in that order. A missing measurement has no estimated substitute.
    pub fn medians_ns(&self) -> [Option<u64>; 3] {
        self.policy_info(|t| t.medians())
            .map(|ns| (ns != 0).then_some(ns))
    }

    pub fn preferred(&self) -> QueuePolicy {
        Self::policies()[self.policy_info(|t| t.winner())]
    }
    fn policies() -> [QueuePolicy; 3] {
        [
            QueuePolicy::Serial,
            QueuePolicy::Overlap,
            QueuePolicy::GraphicsFirst,
        ]
    }
    pub fn settled(&self) -> bool {
        !self.can_compare()
            || (self.policy_info(|t| t.settled())
                && self
                    .tuning
                    .as_ref()
                    .is_none_or(tuning::Participant::settled))
    }
    /// Timing for the most recently submitted batch, when measured.
    pub fn submitted_timing(&self) -> Option<&QueueTiming> {
        self.submitted_timing.as_ref()
    }
    pub fn last_sample(&self) -> Option<QueueSample> {
        self.last
    }
    fn can_compare(&self) -> bool {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        {
            adaptive() && self.independent() && self.intervals.iter().all(|r| r.slots.timed())
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        {
            false
        }
    }
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn poll_scene(&mut self) -> Option<QueueSample> {
        if self.pending.is_some() {
            self.poll()
        } else {
            None
        }
    }
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn scene_trial(&mut self) -> bool {
        self.can_compare()
            && !self.trial.reuse_serial()
            && (self.pending.is_none() || self.trial.winner() != 0)
    }
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn check_scene_inputs(&self) -> Result<(), String> {
        if !self.available() {
            return Err("queue work in flight or unsupported transfer usage".into());
        }
        Ok(())
    }
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn release_scene(&mut self, inputs: &[Resource]) {
        for &id in inputs {
            self.programs.invalidate(&self.arena, id);
            for p in self
                .intervals
                .iter_mut()
                .flat_map(|w| &mut w.producers)
                .chain(self.primary.values_mut())
            {
                if p.inputs.contains(&id) {
                    p.group = None;
                }
            }
            self.arena.release_import(id);
        }
    }
    fn available(&self) -> bool {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        {
            self.independent()
                && self.intervals.iter().all(|r| r.slots.available())
                && self
                    .intervals
                    .iter()
                    .flat_map(|r| &r.region.preserve)
                    .all(|v| {
                        self.arena
                            .buffer(v.resource)
                            .is_ok_and(|b| b.usage().contains(wgpu::BufferUsages::COPY_DST))
                            || self
                                .arena
                                .texture(v.resource)
                                .is_ok_and(|t| t.usage().contains(wgpu::TextureUsages::COPY_DST))
                    })
                && self
                    .intervals
                    .iter()
                    .flat_map(|r| &r.region.snapshots)
                    .all(|v| {
                        let id = v.resource;
                        self.arena
                            .buffer(id)
                            .is_ok_and(|b| b.usage().contains(wgpu::BufferUsages::COPY_SRC))
                            || self
                                .arena
                                .texture(id)
                                .is_ok_and(|t| t.usage().contains(wgpu::TextureUsages::COPY_SRC))
                    })
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        {
            false
        }
    }
    /// Nonblocking. A missing or failed measurement can never win.
    pub fn poll(&mut self) -> Option<QueueSample> {
        let _ = self.lane.device.poll(wgpu::PollType::Poll);
        let p = self.pending.as_mut()?;
        let result = match p.receipt.poll() {
            Ok(Some(measured)) => {
                self.details.clone_from(&measured.intervals);
                Some(measured.summary)
            }
            Ok(None) if p.age < 120 => {
                p.age += 1;
                return None;
            }
            _ => {
                self.queries = None;
                None
            }
        };
        if p.auto {
            self.trial.complete(result.map(|v| v.gpu_ns));
        }
        if result.is_none() {
            self.details.clear();
        }
        self.last = result;
        self.pending = None;
        result
    }
    /// Record non-producer callbacks exactly once. Submit only if recording
    /// succeeded. Neither command encoder is exposed after this call.
    pub fn submit(
        &mut self,
        policy: QueuePolicy,
        record: impl FnMut(&Scheduled, Bindings<'_>, &mut wgpu::CommandEncoder) -> Result<(), String>,
    ) -> Result<wgpu::SubmissionIndex, String> {
        self.submit_inner(policy, None, ScheduleProbe::Normal, record)
    }
    pub(super) fn submit_registered(
        &mut self,
        policy: QueuePolicy,
        width: Option<usize>,
    ) -> Result<wgpu::SubmissionIndex, String> {
        self.managed_turn(policy, width)
    }
    fn submit_inner(
        &mut self,
        policy: QueuePolicy,
        width: Option<usize>,
        probe: ScheduleProbe,
        mut record: impl FnMut(
            &Scheduled,
            Bindings<'_>,
            &mut wgpu::CommandEncoder,
        ) -> Result<(), String>,
    ) -> Result<wgpu::SubmissionIndex, String> {
        self.submitted_timing = None;
        if let Some(replay) = &self.replay
            && self.timeline.is_none()
        {
            let (next, changed) =
                replay.activate(&self.lane, &mut self.arena, &mut self.heap_report)?;
            for id in changed {
                self.programs.invalidate(&self.arena, id);
                for draw in self.draws.values_mut() {
                    draw.invalidate(id);
                }
            }
            self.timeline = Some(next);
        }
        let boundary = inspect::frame::begin_submission();
        if self.pending.is_some() || (self.independent() && !self.available()) {
            self.poll();
        }
        let available = policy != QueuePolicy::Serial && self.available();
        let auto = policy == QueuePolicy::Auto;
        let turn = if auto && available && self.can_compare() && self.pending.is_none() {
            self.trial.next()
        } else {
            None
        };
        let selected = if !available {
            QueuePolicy::Serial
        } else if auto {
            Self::policies()[turn.unwrap_or_else(|| self.trial.winner())]
        } else {
            policy
        };
        let split = selected != QueuePolicy::Serial;
        // Additional queries change the workload. Never mix a diagnostic
        // recording with the automatic controller's samples.
        let detailed = probe == ScheduleProbe::Profile
            || (matches!(
                probe,
                ScheduleProbe::Normal | ScheduleProbe::Policy(_, false)
            ) && capturing()
                && turn.is_none()
                && (!auto || self.settled()));
        let measure = probe != ScheduleProbe::Busy
            && (!matches!(probe, ScheduleProbe::Policy(_, false)) || detailed)
            && self.timed
            && self.pending.is_none()
            && (!auto || turn.is_some() || detailed)
            && (!split || self.can_compare());
        let d = &self.lane.device;

        if !split {
            for p in self.intervals.iter_mut().flat_map(|r| &mut r.producers) {
                p.bind(d, &self.arena)?;
            }
        }
        for job in self.primary.values_mut() {
            job.bind(d, &self.arena)?;
        }
        for draw in self.draws.values_mut() {
            draw.bind(d, &self.arena)?;
        }
        #[cfg(not(test))]
        let (allow_direct, separate) = (true, false);
        #[cfg(test)]
        let (allow_direct, separate) = (!self.bridge, self.separate);
        let direct =
            allow_direct && split && self.intervals.iter().any(|r| !r.region.direct.is_empty());
        self.programs.bind(&self.arena, direct)?;
        let programs = &self.programs;
        let output = self.io.begin(d)?;
        let io = &self.io;
        let draws = &self.draws;
        let transfers = &self.transfers;
        let primary = &self.primary;
        let arena = &self.arena;
        let has = |i| {
            programs.has(i)
                || io.has(i)
                || primary.contains_key(&i)
                || draws.contains_key(&i)
                || transfers.contains_key(&i)
        };
        let pairs = self.intervals.iter().map(Interval::pairs).sum::<usize>();
        // The short profile series measures compute producers individually.
        // Queue-policy trials and user diagnostics keep normal batching.
        let individual = probe == ScheduleProbe::Profile;
        let layout = if measure && detailed {
            commands::Layout::new(self, split, pairs, individual)
        } else {
            None
        };
        // A captured frame can have a different number of physical passes.
        // Its query set must never be reused by a normal scheduling trial.
        let extra = layout
            .as_ref()
            .map(|l| crate::viewport_gpu_timing::QueryPages::new(d, pairs + l.extra()));
        let queries = extra.as_ref().or_else(|| {
            measure.then(|| {
                &*self
                    .queries
                    .get_or_insert_with(|| crate::viewport_gpu_timing::QueryPages::new(d, pairs))
            })
        });
        let stamps = commands::Stamps(layout.as_deref().zip(queries));
        let registered = |stage: &Scheduled, b: Bindings<'_>, e: &mut wgpu::CommandEncoder| {
            stamps.record(stage.index, e, |e| {
                if programs.has(stage.index) {
                    programs.record(arena, stage, direct, individual, io, e)
                } else if io.has(stage.index) {
                    io.record(stage, b, e, output.as_ref(), split, direct)
                } else if let Some(job) = primary.get(&stage.index) {
                    job.record(arena, e, &stage.name)
                } else if let Some(draw) = draws.get(&stage.index) {
                    draw.record(e, false)
                } else if let Some(copy) = transfers.get(&stage.index) {
                    copy.record(arena, e, None)
                } else {
                    Err(format!("missing registered command for {}", stage.name))
                }
            })
        };
        let mut callback = |p: &Scheduled, b: Bindings<'_>, e: &mut wgpu::CommandEncoder| {
            if has(p.index) {
                registered(p, b, e)
            } else {
                record(p, b, e)
            }
        };
        // All callbacks and all consumer bind groups are recorded before
        // the first enqueue, including callbacks after the last join.
        let mut windows = Vec::new();
        let mut offset = 0;
        let offsets = self
            .intervals
            .iter()
            .map(|r| {
                let base = offset;
                offset += r.pairs() * 2;
                if measure {
                    windows.push((r.pairs() * 2, None));
                }
                base
            })
            .collect::<Vec<_>>();
        // A submitted native event and its activation list are single-use,
        // including when a later interval fails. Commands::submit keeps the
        // ownership alive until the graphics queue's completion callback.
        let ownership = self.timeline.take();
        let timeline = ownership.as_ref();
        let frame = intervals::Recording {
            arena,
            timeline,
            draws,
            transfers,
            split,
            allow_direct,
            separate,
            queries,
            stamps,
            offsets: &offsets,
        };
        let mut serial = || {
            self.intervals
                .iter()
                .enumerate()
                .map(|(i, r)| r.record(frame, i, |_| Ok(false), &mut callback))
                .collect::<Result<Vec<_>, String>>()
        };
        #[cfg(not(target_family = "wasm"))]
        let (mut packets, ranges) = if let Some(n) = width {
            self.recorder.run(n, frame, &self.intervals, registered)?
        } else {
            (serial()?, 1)
        };
        #[cfg(target_family = "wasm")]
        let (mut packets, ranges) = {
            let _ = width;
            (serial()?, 1)
        };
        let resolved = packets.last_mut().and_then(|p| p.primary.take());
        let index = if split {
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            {
                // A single tracked clear initializes each distinct allocation
                // before its first native use. It participates in the normal
                // input semaphore instead of a CPU wait during construction.
                if !self.initialize.is_empty() {
                    let mut init = heap::Encoder::new(d, timeline);
                    for buffer in &self.initialize {
                        init.clear_buffer(buffer, 0, None);
                    }
                    packets[0].prelude.insert(0, init.finish());
                }
                let mut last = None;
                for (i, (r, packet)) in self.intervals.iter_mut().zip(packets).enumerate() {
                    let tx = if measure {
                        let (tx, rx) = mpsc::sync_channel(1);
                        windows[i].1 = Some(rx);
                        Some(Reporter::new(tx, layout.as_deref(), i))
                    } else {
                        None
                    };
                    let result = r.slots.submit(
                        &self.lane.queue,
                        packet.prelude,
                        packet.first,
                        packet.joins,
                        tx,
                        selected == QueuePolicy::GraphicsFirst,
                    );
                    match result {
                        Ok(idx) => last = Some(idx),
                        Err(e) => {
                            // A native device failure can occur after an earlier
                            // interval was submitted. Retire its imports too.
                            self.retire_frames();
                            self.queries = None;
                            return Err(e);
                        }
                    }
                }
                self.initialize.clear();
                last.ok_or("missing compute intervals")?
            }
            #[cfg(not(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            )))]
            {
                return Err("unexpected native submission".into());
            }
        } else {
            heap::Commands::submit_many(&self.lane.queue, packets.into_iter().map(|p| p.first))?
        };
        if let Some(primary) = resolved {
            let receipt = QueueTiming::new(
                Pending {
                    policy: selected,
                    commands: layout,
                    primary,
                    windows,
                    times: None,
                    ready: Vec::new(),
                },
                self.lane.queue.get_timestamp_period(),
            );
            inspect::frame::queue(&receipt);
            self.submitted_timing = Some(receipt.clone());
            if probe == ScheduleProbe::Normal && (!auto || turn.is_some()) {
                self.pending = Some(Tracked {
                    auto,
                    age: 0,
                    receipt,
                });
            }
        }
        event(|| {
            let sum = |f: fn(&schedule::Fork) -> u64| {
                self.intervals
                    .iter()
                    .map(|r| f(&r.region))
                    .fold(0u64, u64::saturating_add)
            };
            let passes = &self.arena.plan().passes;
            let segments = self
                .intervals
                .iter()
                .map(|interval| {
                    let fork = &interval.region;
                    let ids = |a, b| passes[a..b].iter().map(|p| p.index).collect::<Vec<_>>();
                    let joins = if split {
                        fork.joins
                            .iter()
                            .filter_map(|(pos, _)| passes.get(*pos).map(|p| p.index))
                            .collect::<Vec<_>>()
                    } else {
                        Vec::new()
                    };
                    serde_json::json!({
                        "prelude":ids(interval.range.start,fork.start),
                        "producers":ids(fork.start,fork.end),
                        "graphics":ids(fork.end,interval.cut),
                        "joins":joins,
                        "tail":ids(interval.cut,interval.range.end)
                    })
                })
                .collect::<Vec<_>>();
            let views=self.intervals.iter().enumerate().flat_map(|(i,r)| r.region.slices.iter().map(move |(id,s)|{
                let users=r.region.operands.iter().enumerate().filter_map(|(j,ops)|
                    ops.contains(id).then_some(passes[r.region.start+j].index)).collect::<Vec<_>>();
                serde_json::json!({"interval":i,"resource":id.resource.0,"start":s.span.start,"end":s.span.end,
                    "ranges":s.ranges().map(|r|[r.start,r.end]).collect::<Vec<_>>(),"bytes":s.kind.bytes(),
                    "slot":r.mapping[r.region.slots[id]],"tasks":users,"snapshot":r.region.snapshots.contains(id),
                    "recycled":r.region.reused_images.contains(id),"writeback":r.region.preserve.contains(id),
                    "full_overwrite":r.region.full_store.contains(id)})
            })).collect::<Vec<_>>();
            let returns = sum(|r| r.return_bytes);
            let bypass = if direct { sum(|r| r.direct_bytes) } else { 0 };
            serde_json::json!({"type":"queue_plan","plan_key":self.arena.plan().trace_key(),"timing_id":self.submitted_timing.as_ref().map(QueueTiming::id),"policy":format!("{selected:?}"),"independent":split,
            "vulkan_families":self.lane.vulkan_families(),"segments":segments,
            "compute_candidates":self.compute_candidates().collect::<Vec<_>>(),"primary":self.primary_kernels().collect::<Vec<_>>(),
            "staging_bytes":self.private_bytes,"uses_direct":direct,"skipped_setup":self.skipped_setup,"individual_profile":individual,
            "compute_submissions":if split{sum(|r|r.joins.len() as u64)}else{0},
            "workload":self.policy_info(|t|t.key()).map(|v|format!("{v:016x}")),
            "restored":self.policy_info(|t|t.restored()),"settled":self.settled(),
            "medians_ns":self.medians_ns(),"preferred":format!("{:?}",self.preferred()),
            "logical_staging_bytes":sum(|r|r.logical_bytes),
            "private_image_reuses":self.intervals.iter().enumerate().flat_map(|(i,r)|r.region.reused_images.iter().map(move |id|[i,id.resource.0,r.mapping[r.region.slots[id]]])).collect::<Vec<_>>(),
            "private_views":views,"terminal_producers":if split{self.terminal_producers().collect::<Vec<_>>()}else{Vec::new()},
            "private_slots":self.intervals.iter().flat_map(|r|r.region.slots.iter().map(|(id,slot)|[id.resource.0,r.mapping[*slot]])).collect::<Vec<_>>(),
            "input_bytes":if split{sum(|r|r.upload_bytes)}else{0},
            "return_bytes":if split{returns-bypass}else{0},
            "published":if split{self.intervals.iter().flat_map(|r|r.region.publish.values().flatten().map(|id|id.resource.0)).collect::<Vec<_>>()}else{Vec::new()},
            "direct_bytes":bypass,
            "direct_results":if direct{self.intervals.iter().flat_map(|r|r.region.direct.keys().map(|id|id.resource.0)).collect::<Vec<_>>()}else{Vec::new()},
            "internal_reads":if split{sum(|r|r.internal_reads as u64)}else{0},
            "boundary_joins":if split{sum(|r|r.boundary_joins as u64)}else{0},
            "image_edges":if split{self.intervals.iter().flat_map(|r|r.image_edges()).collect::<Vec<_>>()}else{Vec::new()},
            "native_images":if split{self.intervals.iter().map(|r|r.region.kinds.iter().filter(|k|!matches!(k,Kind::Buffer{..})).count()).sum::<usize>()}else{0},
            "texture_reads":transfers.values().filter(|transfer|!transfer.to_image).count(),
            "texture_writes":transfers.values().filter(|transfer|transfer.to_image).count(),
            "indirect_checks":if split{sum(|r|r.indirect.len() as u64)}else{0},
            "direct_uploads":if split{sum(|r|(r.image_sources.len()+r.uploads.len()) as u64)}else{0},
            "staged_direct_bytes":if split{sum(|r|r.staged_bytes)}else{0},
            "forks":self.forks().collect::<Vec<_>>(),
            "fork":self.fork_after(),"joins":self.join_points().collect::<Vec<_>>()})
        });
        if let Some(boundary) = boundary {
            let mut submitted = self.arena.plan().clone();
            submitted.timing_id = self.submitted_timing.as_ref().map(QueueTiming::id);
            if !split {
                for p in &mut submitted.passes {
                    p.on_compute = false;
                    p.waits.clear();
                }
            }
            boundary.finish(&self.arena, &submitted);
            inspect::observe_submission(submitted);
        }
        if timeline.is_some() || !self.heap_report.buffers.is_empty() {
            self.heap_report.emit(&self.lane.device, self.arena.plan());
        }
        self.readback = self.io.finish(&self.lane.device, &index, output);
        self.retire_frames();
        self.ranges = ranges;
        self.individual = individual;
        self.used = split;
        self.direct = direct;
        Ok(index)
    }
}
