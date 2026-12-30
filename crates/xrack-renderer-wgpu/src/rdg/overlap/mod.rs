//! Independent private producers overlap a graphics prefix. Each output
//! joins at its earliest consumer. Record everything before submission.
use super::*;
pub(super) mod automatic;
mod direct;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
mod lanes;
pub(super) mod schedule;
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "windows", target_os = "linux")
))]
pub(super) use lanes::{Join, NativeBatch};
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

fn sample(values: &[u64], native: Option<[u64; 3]>, period: f32) -> Option<QueueSample> {
    if let [start, end] = *values {
        if native.is_some() || !period.is_finite() || period <= 0. || start == 0 || end <= start {
            return None;
        }
        let span = ((end - start) as f64 * f64::from(period)).round() as u64;
        return (1..=1_000_000_000).contains(&span).then_some(QueueSample {
            policy: QueuePolicy::Serial,
            independent: false,
            gpu_ns: span,
            compute_ns: 0,
            graphics_ns: span,
            overlap_ns: 0,
            compute_range: [0, 0],
            graphics_range: [0, span],
            join_range: [span, span],
        });
    }
    let (front, values) = match values {
        [start, upload, a, ..]
            if values.len() == 6 && *start != 0 && start <= upload && upload <= a =>
        {
            (Some(*start), &values[2..])
        }
        _ => (None, values),
    };
    let &[a, b, c, d] = values else { return None };
    if !period.is_finite() || period <= 0. || a == 0 || b < a || c < b || d < c {
        return None;
    }
    let (start, compute, graphics, overlap) = if let Some([first, x, y]) = native {
        #[cfg(test)]
        if std::env::var_os("XRACK_TEST_QUEUE_TRACE").is_some() {
            println!("clock,{a},{b},{c},{d},{first},{x},{y}");
        }
        if first == 0 || first > x || y <= x || y > c {
            return None;
        }
        (
            a.min(first),
            y - x,
            b - a,
            b.min(y).saturating_sub(a.max(x)),
        )
    } else {
        (a, b - a, c - b, 0)
    };
    let ns = |n| (n as f64 * f64::from(period)).round() as u64;
    let origin = front.map_or(start, |v| v.min(start));
    let gpu_ns = ns(d - origin);
    let range = |x, y| [ns(x - origin), ns(y - origin)];
    let (compute_range, graphics_range, join_range) = if let Some([_, x, y]) = native {
        (range(x, y), range(a, b), range(b, c))
    } else {
        (range(a, b), range(b, c), range(c, c))
    };
    if compute == 0 || graphics == 0 || !(1..=1_000_000_000).contains(&gpu_ns) {
        return None;
    }
    Some(QueueSample {
        policy: if native.is_some() {
            QueuePolicy::Overlap
        } else {
            QueuePolicy::Serial
        },
        compute_range,
        graphics_range,
        join_range,
        independent: native.is_some(),
        gpu_ns,
        compute_ns: ns(compute),
        graphics_ns: ns(graphics),
        overlap_ns: ns(overlap),
    })
}

struct Pending {
    policy: QueuePolicy,
    auto: bool,
    age: u8,
    primary: mpsc::Receiver<Option<Vec<u64>>>,
    native: Option<mpsc::Receiver<Option<[u64; 3]>>>,
    times: Option<Vec<u64>>,
}
impl Pending {
    fn read(&mut self, period: f32) -> Result<Option<QueueSample>, mpsc::TryRecvError> {
        if self.times.is_none() {
            self.times = self.primary.try_recv()?;
        }
        let Some(times) = &self.times else {
            return Ok(None);
        };
        let native = if let Some(rx) = &self.native {
            let Some(t) = rx.try_recv()? else {
                return Ok(None);
            };
            Some(t)
        } else {
            None
        };
        Ok(sample(times, native, period).map(|s| QueueSample {
            policy: self.policy,
            ..s
        }))
    }
}

#[derive(Clone, Copy)]
pub struct ProducerSpec<'a> {
    pub pass: usize,
    pub wgsl: &'a str,
    pub groups: [u32; 3],
}
struct Prepared {
    pass: usize,
    group: Option<wgpu::BindGroup>,
    inputs: Vec<Resource>,
    in_place: bool,
    pipeline: wgpu::ComputePipeline,
    groups: [u32; 3],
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
            encoder.clear_buffer(arena.buffer(self.output)?, 0, None);
        }
        let group = self.group.as_ref().ok_or("missing primary binding")?;
        dispatches(
            encoder,
            label,
            [Dispatch {
                pipeline: &self.pipeline,
                groups: std::slice::from_ref(group),
                grid: self.groups,
            }],
        );
        Ok(())
    }
    fn bind(&mut self, device: &wgpu::Device, arena: &Arena) -> Result<(), String> {
        if self.group.is_none() {
            let entries = std::iter::once(self.output)
                .chain(self.inputs.iter().copied())
                .enumerate()
                .map(|(i, id)| {
                    Ok(wgpu::BindGroupEntry {
                        binding: i as u32,
                        resource: arena.buffer(id)?.as_entire_binding(),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            self.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RDG serial storage"),
                layout: &self.pipeline.get_bind_group_layout(0),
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
    frames: BTreeMap<Resource, Option<std::sync::Arc<()>>>,
    draws: BTreeMap<usize, direct::Draw>,
    transfers: BTreeMap<usize, pixels::Copy>,
    direct: bool,
    #[cfg(test)]
    bridge: bool,
    #[cfg(test)]
    separate: bool,
    arena: Arena,
    lane: ComputeLane,
    producers: Vec<Prepared>,
    primary: BTreeMap<usize, Prepared>,
    cut: usize,
    region: schedule::Fork,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    slots: lanes::Slots,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    private: BTreeMap<Resource, wgpu::Buffer>,
    signature: u64,
    trial: crate::specialization::QueueTrial,
    queries: Option<crate::viewport_gpu_timing::QueryPages>,
    pending: Option<Pending>,
    last: Option<QueueSample>,
    used: bool,
    timed: bool,
    private_bytes: u64,
}

impl OverlapArena {
    pub(super) fn prepare(
        lane: ComputeLane,
        mut arena: Arena,
        graph: &FrameGraph,
        schedule: Plan,
        native: bool,
        programs: &[ProducerSpec<'_>],
        primary: &[ProducerSpec<'_>],
        staging_limit: u64,
    ) -> Result<Self, String> {
        let plan = &schedule;
        let count = programs.len();
        if count > 0 && count >= plan.passes.len() {
            return Err("missing producer batch or consumer".into());
        }
        let mut compiled = Vec::with_capacity(count);
        let region = schedule::Fork::inspect(graph, plan, programs)?;
        let fork = region.start;
        let from = region.end;
        let cut = region.window(plan);
        let mut copies = Vec::new();
        let prefix = plan.passes[fork..from].iter().map(|stage| {
            programs
                .iter()
                .find(|p| p.pass == stage.index)
                .ok_or("producers must form one live region")
        });
        for job in prefix.chain(primary.iter().map(Ok)) {
            let spec = job?;
            let stage = plan
                .passes
                .iter()
                .find(|s| s.index == spec.pass)
                .ok_or("managed kernel was culled")?;
            let offload = compiled.len() < count;
            let task = &graph.tasks[stage.index];
            let dst = task
                .uses
                .iter()
                .find(|u| u.access.writes())
                .ok_or("missing compute output")?;
            let output = dst.resource;
            let in_place = dst.access == Access::StorageReadWrite;
            let inputs = task
                .uses
                .iter()
                .filter(|u| u.access == Access::StorageRead)
                .map(|u| u.resource)
                .collect::<Vec<_>>();
            let sizes = inputs
                .iter()
                .map(|id| graph.resources[id.0].kind.bytes())
                .collect::<Vec<_>>();
            let (_, words) = lane.compile(
                plan,
                spec.pass,
                spec.wgsl,
                spec.groups,
                in_place,
                &sizes,
                offload,
            )?;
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
            compiled.push((*spec, output, words, in_place, inputs));
        }
        arena.replace_with_copy(graph, plan.clone(), &copies)?;
        let d = &lane.device;
        let timed = d.features().contains(
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
        );
        let mut producers = Vec::with_capacity(count);
        let mut local = BTreeMap::new();
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let mut slots = lanes::Slots::default();
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let mut private = lanes::storage(d, &region, native && region.bytes <= staging_limit);
        for (spec, output, _words, in_place, inputs) in compiled {
            let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("RDG producer"),
                source: wgpu::ShaderSource::Wgsl(spec.wgsl.into()),
            });
            let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("RDG producer"),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
            let prepared = Prepared {
                pass: spec.pass,
                pipeline,
                group: None,
                inputs,
                in_place,
                groups: spec.groups,
                output,
            };
            if producers.len() < count {
                #[cfg(all(
                    target_arch = "x86_64",
                    any(target_os = "windows", target_os = "linux")
                ))]
                if !private.is_empty()
                    && slots.len() == producers.len()
                    && let Err(error) =
                        slots.add(&lane, &private, &prepared, &_words, spec, timed, &region)
                {
                    tracing::warn!(%error,"using serial producer batch");
                    private.clear();
                    slots = lanes::Slots::default();
                }
                producers.push(prepared);
            } else {
                local.insert(spec.pass, prepared);
            }
        }
        let (signature, complete) = automatic::identity(graph, plan, programs, primary);
        let mut executor = Self {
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
            producers,
            primary: local,
            cut,
            region,
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            slots: if slots.len() == count {
                slots
            } else {
                lanes::Slots::default()
            },
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            private,
            signature,
            trial: crate::specialization::QueueTrial::new(),
            queries: None,
            pending: None,
            last: None,
            used: false,
            timed,
            private_bytes: 0,
        };
        if executor.independent() {
            executor.private_bytes = executor.region.bytes;
        }
        for (position, p) in executor.arena.plan().passes.iter().enumerate() {
            if let Some(Program::StorageDraw(shader)) = &graph.tasks[p.index].program {
                let draw = direct::Draw::prepare(&executor, graph, position, shader)?;
                executor.draws.insert(p.index, draw);
            } else if let Some(copy) = pixels::Copy::from(p, &graph.tasks[p.index]) {
                executor.transfers.insert(p.index, copy);
            }
        }
        if complete {
            executor.set_workload(());
        }
        Ok(executor)
    }
    pub fn arena(&self) -> &Arena {
        &self.arena
    }
    pub fn import_buffer(&mut self, id: Resource, b: &wgpu::Buffer) -> Result<(), String> {
        self.arena.import_buffer(id, b)?;
        for draw in self.draws.values_mut() {
            draw.invalidate(id);
        }
        for p in self.producers.iter_mut().chain(self.primary.values_mut()) {
            if p.inputs.contains(&id) {
                p.group = None;
            }
        }
        Ok(())
    }
    pub fn import_texture(&mut self, id: Resource, t: &wgpu::Texture) -> Result<(), String> {
        self.arena.import_texture(id, t)?;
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
        if self.arena.plan().lifetime(id).is_none_or(|r| !r.imported)
            || self
                .arena
                .plan()
                .passes
                .iter()
                .flat_map(|p| p.uses.iter())
                .any(|u| u.resource == id && u.access.writes())
        {
            return Err("offscreen frames require a live, read-only image import".into());
        }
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
            self.slots.len() != 0
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        {
            false
        }
    }
    /// (First consumer pass index, producer count) in primary queue order.
    pub fn join_points(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.region
            .joins
            .iter()
            .map(|(pos, slots)| (self.arena.plan().passes[*pos].index, slots.len()))
    }
    pub fn compute_candidates(&self) -> impl Iterator<Item = usize> + '_ {
        self.producers.iter().map(|p| p.pass)
    }
    pub fn primary_kernels(&self) -> impl Iterator<Item = usize> + '_ {
        self.primary.keys().copied()
    }
    pub fn fork_after(&self) -> Option<usize> {
        self.region
            .start
            .checked_sub(1)
            .map(|i| self.arena.plan().passes[i].index)
    }
    /// Input snapshots and primary copies for the selected independent path.
    /// A direct consumer reads private storage without an output copy.
    pub fn transfer_bytes(&self) -> (u64, u64) {
        if !self.independent() {
            return (0, 0);
        }
        (
            self.region.upload_bytes,
            self.region.return_bytes - self.region.direct_bytes,
        )
    }
    pub fn private_bytes(&self) -> u64 {
        self.private_bytes
    }
    pub fn used_independent(&self) -> bool {
        self.used
    }
    /// Whether the last submission read the producer in place, without
    /// transferring its contents into the ordinary arena buffer.
    pub fn used_direct(&self) -> bool {
        self.direct
    }
    /// Include the cost and implementation revision of externally recorded
    /// callbacks in the profile. Managed programs already include their WGSL,
    /// bindings, device limits, graph shape and selected queue assignments.
    /// Changing this key discards outstanding timing tickets from the old work.
    pub fn set_workload(&mut self, work: impl std::hash::Hash) {
        if self.can_compare() && self.trial.select(&self.lane.device, self.signature, work) {
            self.pending = None;
            self.queries = None;
            self.last = None;
        }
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
        self.trial
            .feedback(self.signature, size, self.can_compare())
    }

    /// Median GPU duration for serial, compute-first and graphics-first,
    /// in that order. A missing measurement has no estimated substitute.
    pub fn medians_ns(&self) -> [Option<u64>; 3] {
        self.trial.medians().map(|ns| (ns != 0).then_some(ns))
    }

    pub fn preferred(&self) -> QueuePolicy {
        Self::policies()[self.trial.winner()]
    }
    fn policies() -> [QueuePolicy; 3] {
        [
            QueuePolicy::Serial,
            QueuePolicy::Overlap,
            QueuePolicy::GraphicsFirst,
        ]
    }
    pub fn settled(&self) -> bool {
        !self.can_compare() || self.trial.settled()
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
            adaptive() && self.independent() && self.slots.timed()
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        {
            false
        }
    }
    fn available(&self) -> bool {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        {
            self.independent()
                && self.slots.available()
                && self.region.snapshots.iter().all(|&id| {
                    self.arena
                        .buffer(id)
                        .is_ok_and(|b| b.usage().contains(wgpu::BufferUsages::COPY_SRC))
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
        let result = match p.read(self.lane.queue.get_timestamp_period()) {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) if p.age < 120 => {
                p.age += 1;
                return None;
            }
            Err(_) => {
                self.queries = None;
                None
            }
        };
        if p.auto {
            self.trial.complete(result.map(|t| t.gpu_ns));
        }
        if let Some(v) = result {
            event(|| {
                serde_json::json!({"type":"queues","policy":format!("{:?}",v.policy),"independent":v.independent,"gpu_ns":v.gpu_ns,
                "compute_ns":v.compute_ns,"graphics_ns":v.graphics_ns,"overlap_ns":v.overlap_ns,
                "compute_range":v.compute_range,"graphics_range":v.graphics_range,"join_range":v.join_range,
                "fork":self.fork_after(),"joins":self.join_points().collect::<Vec<_>>() })
            });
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
        mut record: impl FnMut(
            &Scheduled,
            Bindings<'_>,
            &mut wgpu::CommandEncoder,
        ) -> Result<(), String>,
    ) -> Result<wgpu::SubmissionIndex, String> {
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
        let measure = self.timed
            && self.pending.is_none()
            && (!auto || turn.is_some())
            && (!split || self.can_compare());
        let d = &self.lane.device;
        let mut first = d.create_command_encoder(&Default::default());
        let passes = &self.arena.plan().passes;
        for job in self.primary.values_mut() {
            job.bind(d, &self.arena)?;
        }
        for draw in self.draws.values_mut() {
            draw.bind(d, &self.arena)?;
        }
        let draws = &self.draws;
        let transfers = &self.transfers;
        let primary = &self.primary;
        let arena = &self.arena;
        let mut record = |stage: &Scheduled, b: Bindings<'_>, e: &mut wgpu::CommandEncoder| {
            if let Some(job) = primary.get(&stage.index) {
                job.record(arena, e, &stage.name)
            } else if let Some(draw) = draws.get(&stage.index) {
                draw.record(e, false)
            } else if let Some(copy) = transfers.get(&stage.index) {
                copy.record(arena, e, None)
            } else {
                record(stage, b, e)
            }
        };
        let seeded = self.region.seeded();
        let offset = if seeded { 2 } else { 0 };
        let primary_only = self.producers.is_empty();
        let queries = measure.then(|| {
            self.queries.get_or_insert_with(|| {
                crate::viewport_gpu_timing::QueryPages::new(
                    d,
                    if primary_only {
                        1
                    } else if seeded {
                        3
                    } else {
                        2
                    },
                )
            })
        });
        let stamp = |enc: &mut wgpu::CommandEncoder, i: usize| {
            if let Some(q) = queries.as_ref() {
                if !primary_only {
                    q.stamp(enc, i + offset);
                } else if matches!(i, 0 | 3) {
                    q.stamp(enc, usize::from(i == 3));
                }
            }
        };
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let mut prelude = Vec::new();
        if seeded {
            if let Some(q) = queries.as_ref() {
                q.stamp(&mut first, 0);
            }
            let stop = if split {
                self.region.start - self.region.image_sources.len()
            } else {
                self.region.start
            };
            self.arena
                .record(&passes[..stop], &mut first, &mut record)?;
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            if split {
                prelude.push(first.finish());
                first = d.create_command_encoder(&Default::default());
                lanes::upload(
                    &mut first,
                    &self.arena,
                    &self.private,
                    &self.region,
                    transfers,
                )?;
            }
            if let Some(q) = queries.as_ref() {
                q.stamp(&mut first, 1);
            }
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            if split {
                prelude.push(first.finish());
                first = d.create_command_encoder(&Default::default());
            }
        }
        stamp(&mut first, 0);
        if !split {
            for p in &mut self.producers {
                p.bind(d, &self.arena)?;
                p.record(&self.arena, &mut first, "RDG serial producer")?;
            }
        }
        if !split {
            stamp(&mut first, 1);
        }
        self.arena
            .record(&passes[self.region.end..self.cut], &mut first, &mut record)?;
        stamp(&mut first, if split { 1 } else { 2 });
        let direct = split && !self.region.direct.is_empty();
        #[cfg(test)]
        let direct = direct && !self.bridge;
        let (index, native, primary) = if split {
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            {
                let prefix = first.finish();
                let mut groups = Vec::with_capacity(self.region.joins.len());
                let mut primary = None;
                for (i, (start, indices)) in self.region.joins.iter().enumerate() {
                    let end = self.region.joins.get(i + 1).map_or(passes.len(), |v| v.0);
                    let mut tail = d.create_command_encoder(&Default::default());
                    for &slot in indices {
                        let id = self.producers[slot].output;
                        if self.region.publish.contains(&slot)
                            && !(direct && self.region.direct.contains_key(&id))
                        {
                            self.slots.copy(slot, &mut tail, self.arena.buffer(id)?)?;
                        }
                    }
                    let last = i + 1 == self.region.joins.len();
                    if last {
                        stamp(&mut tail, 2);
                    }
                    let mut next = *start;
                    let mut buffers = Vec::with_capacity(2);
                    if direct {
                        for (pos, p) in passes.iter().enumerate().take(end).skip(*start) {
                            let draw = draws.get(&p.index).filter(|d| d.reads_private());
                            let copy = transfers.get(&p.index).filter(|c| {
                                c.to_image && self.region.direct.contains_key(&c.buffer)
                            });
                            if draw.is_none() && copy.is_none() {
                                continue;
                            }
                            if next < pos {
                                // A user callback can retain its encoder. Flush private
                                // commands on both sides of every untrusted interval.
                                buffers.push(tail.finish());
                                let mut ordinary = d.create_command_encoder(&Default::default());
                                self.arena.record(
                                    &passes[next..pos],
                                    &mut ordinary,
                                    &mut record,
                                )?;
                                buffers.push(ordinary.finish());
                                tail = d.create_command_encoder(&Default::default());
                            }
                            if let Some(draw) = draw {
                                draw.record(&mut tail, true)?;
                            } else if let Some(copy) = copy {
                                let source = self
                                    .private
                                    .get(&copy.buffer)
                                    .ok_or("missing native image source")?;
                                copy.record(arena, &mut tail, Some(source))?;
                            }
                            next = pos + 1;
                        }
                    }
                    if next < end {
                        buffers.push(tail.finish());
                        tail = d.create_command_encoder(&Default::default());
                        self.arena
                            .record(&passes[next..end], &mut tail, &mut record)?;
                    }
                    if last {
                        stamp(&mut tail, 3);
                        primary = queries.as_ref().map(|q| q.finish(&mut tail));
                    }
                    buffers.push(tail.finish());
                    groups.push(Join {
                        slots: indices.clone(),
                        #[cfg(test)]
                        separate: self.separate,
                        buffers,
                    });
                }
                let (tx, rx) = if measure {
                    let (tx, rx) = mpsc::sync_channel(1);
                    (Some(tx), Some(rx))
                } else {
                    (None, None)
                };
                (
                    self.slots.submit(
                        &self.lane.queue,
                        prelude,
                        prefix,
                        groups,
                        tx,
                        selected == QueuePolicy::GraphicsFirst,
                    )?,
                    rx,
                    primary,
                )
            }
            #[cfg(not(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            )))]
            {
                return Err("unexpected native submission".into());
            }
        } else {
            self.arena
                .record(&passes[self.cut..], &mut first, &mut record)?;
            stamp(&mut first, 3);
            let primary = queries.map(|q| q.finish(&mut first));
            (self.lane.queue.submit([first.finish()]), None, primary)
        };
        if let Some(primary) = primary {
            self.pending = Some(Pending {
                policy: selected,
                auto,
                age: 0,
                primary,
                native,
                times: None,
            });
        }
        event(|| {
            serde_json::json!({"type":"queue_plan","policy":format!("{selected:?}"),"independent":split,
            "compute_candidates":self.compute_candidates().collect::<Vec<_>>(),"primary":self.primary_kernels().collect::<Vec<_>>(),
            "staging_bytes":self.private_bytes,"uses_direct":direct,
            "compute_submissions":if split{self.region.joins.len()}else{0},
            "workload":self.trial.key().map(|v|format!("{v:016x}")),
            "restored":self.trial.restored(),"settled":self.settled(),
            "medians_ns":self.medians_ns(),"preferred":format!("{:?}",self.preferred()),
            "logical_staging_bytes":self.region.logical_bytes,
            "private_slots":self.region.slots.iter().map(|(id,slot)|[id.0,*slot]).collect::<Vec<_>>(),
            "input_bytes":if split{self.region.upload_bytes}else{0},
            "return_bytes":if !split{0}else if direct{self.region.return_bytes-self.region.direct_bytes}else{self.region.return_bytes},
            "direct_bytes":if direct{self.region.direct_bytes}else{0},
            "internal_reads":if split{self.region.internal_reads}else{0},
            "texture_reads":transfers.values().filter(|transfer|!transfer.to_image).count(),
            "texture_writes":transfers.values().filter(|transfer|transfer.to_image).count(),
            "direct_uploads":if split{self.region.image_sources.len()}else{0},
            "fork":self.fork_after(),"joins":self.join_points().collect::<Vec<_>>()})
        });
        if let Some(boundary) = boundary {
            if split {
                boundary.finish(&self.arena, self.arena.plan());
                observe("queue submission", self.arena.plan());
            } else {
                let mut primary = self.arena.plan().clone();
                for p in &mut primary.passes {
                    p.on_compute = false;
                    p.waits.clear();
                }
                boundary.finish(&self.arena, &primary);
                observe("queue submission", &primary);
            }
        }
        self.retire_frames();
        self.used = split;
        self.direct = direct;
        Ok(index)
    }
}
