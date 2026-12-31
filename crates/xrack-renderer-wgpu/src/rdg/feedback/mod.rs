//! GPU-guided rescheduling of an immutable RDG. Only the renderer-owned
//! timestamps feed the history. Every candidate returns through place() for
//! barrier construction, queue fences and lifetime validation.
use super::*;
use crate::viewport_gpu_timing::QueryPages;
use std::sync::mpsc;
mod profile;
#[cfg(test)]
mod tests;

/// Estimated queue completion, allocated bytes and byte-nanoseconds of live
/// data. A single queue has constant total work, so packing breaks that tie.
pub(super) fn cost(plan: &Plan, times: &[u64], parallel: bool) -> (u64, u64, u128) {
    let mut finish = vec![0u64; times.len()];
    let mut queues = [0u64; 2];
    let mut spans = Vec::with_capacity(plan.passes.len());
    for p in &plan.passes {
        let lane = usize::from(parallel && p.on_compute);
        let start = p
            .dependencies
            .iter()
            .fold(queues[lane], |n, &i| n.max(finish[i]));
        let end = start.saturating_add(times[p.index]);
        spans.push((start, end));
        queues[lane] = end;
        finish[p.index] = end;
    }
    let end = queues[0].max(queues[1]);
    let pressure = plan
        .resources
        .iter()
        .flatten()
        .filter(|r| r.slot.is_some())
        .fold(0u128, |sum, r| {
            let first = spans[r.first].0;
            let last = spans.get(r.last).map_or(end, |s| s.1);
            sum.saturating_add(u128::from(r.bytes) * u128::from(last.saturating_sub(first)))
        });
    (end, plan.allocated_bytes, pressure)
}

impl FrameGraph {
    #[cfg(any(test, not(xrg_live)))]
    pub(super) fn critical_order(
        &self,
        live: &[usize],
        edges: &[BTreeSet<usize>],
        times: &[u64],
    ) -> Option<Vec<usize>> {
        if live.len() < 2 {
            return None;
        }
        let mut rank = vec![0u64; times.len()];
        for &i in live.iter().rev() {
            rank[i] = rank[i].saturating_add(times[i]);
            for &j in &edges[i] {
                rank[j] = rank[j].max(rank[i]);
            }
        }
        self.ready_order(live, edges, |i| rank[i])
    }
}

struct Row {
    times: Vec<u64>,
    span: u64,
}
fn sample(plan: &Plan, period: f32, n: usize, values: &[u64]) -> Option<Row> {
    if values.len() != plan.passes.len() * 2 || !period.is_finite() || period <= 0. {
        return None;
    }
    let duration = |a: u64, b: u64| {
        let ns = (b.checked_sub(a)? as f64 * f64::from(period)).round() as u64;
        (a != 0 && (1..=1_000_000_000).contains(&ns)).then_some(ns)
    };
    let mut times = vec![0; n];
    let mut start = u64::MAX;
    let mut end = 0;
    for (p, &[a, b]) in plan.passes.iter().zip(values.as_chunks::<2>().0) {
        times[p.index] = duration(a, b)?;
        start = start.min(a);
        end = end.max(b);
    }
    Some(Row {
        times,
        span: duration(start, end)?,
    })
}

const WINDOW: usize = 5;
fn median(mut values: [u64; WINDOW]) -> u64 {
    values.sort_unstable();
    values[WINDOW / 2]
}

/// Optional standalone wgpu executor. Its first complete batch learns pass
/// costs. It installs a validated order between encodes and reverts a repeatable
/// GPU regression. No extra submissions or waits. Reacquire exported handles
/// from arena() after each encode since a rewrite may replace their backing.
pub struct TimedArena {
    arena: Arena,
    graph: FrameGraph,
    device: wgpu::Device,
    limit: u64,
    queries: Option<QueryPages>,
    pending: Option<mpsc::Receiver<Option<Vec<u64>>>>,
    age: u8,
    invalid: u8,
    period: f32,
    rows: Vec<Row>,
    history: Option<Vec<u64>>,
    profile: Option<profile::Profile>,
    prior: Option<(Plan, u64)>,
    stable: bool,
    warm: bool,
    measurements: [Option<u64>; 2],
    upper: [Option<u64>; 2],
    reverted: bool,
}

impl TimedArena {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        graph: &FrameGraph,
        limit: Option<u64>,
    ) -> Result<Self, String> {
        let optimize = crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native;
        let graph = graph.lower(device, optimize)?.into_owned();
        let mut arena_plan = graph.compile(false)?;
        let limit = limit.unwrap_or(arena_plan.allocated_bytes);
        if arena_plan.allocated_bytes > limit {
            arena_plan = graph.compile_packed(false, Some(limit))?;
        }
        let supported = adaptive()
            && device.features().contains(
                wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS | wgpu::Features::TIMESTAMP_QUERY,
            )
            && arena_plan.passes.len() >= 2
            && arena_plan
                .passes
                .len()
                .checked_mul(16)
                .is_some_and(|bytes| bytes as u64 <= device.limits().max_buffer_size);
        let arena = Arena::allocate(device, &graph, arena_plan)?;
        Ok(Self {
            arena,
            graph,
            device: device.clone(),
            limit,
            period: queue.get_timestamp_period(),
            queries: None,
            pending: None,
            age: 0,
            invalid: 0,
            rows: Vec::new(),
            history: None,
            profile: None,
            prior: None,
            stable: !supported,
            warm: true,
            measurements: [None; 2],
            upper: [None; 2],
            reverted: false,
        })
    }
    pub fn arena(&self) -> &Arena {
        &self.arena
    }
    /// Freeze the learned graph and prepare one independent storage producer.
    /// The returned executor owns submission. Budget private staging separately.
    pub fn into_overlap(
        self,
        lane: &ComputeLane,
        producer: usize,
        wgsl: &str,
        groups: [u32; 3],
        staging_limit: u64,
    ) -> Result<OverlapArena, String> {
        self.into_producers(
            lane,
            &[ProducerSpec {
                pass: producer,
                wgsl,
                grid: Grid::Direct(groups),
            }],
            staging_limit,
        )
    }
    /// Take ownership of every live registered storage kernel, including linked regions. Select
    /// one legal compute fork under both budgets and record the remaining
    /// kernels on the primary queue, including when no fork is profitable.
    /// The callback is only responsible for unrelated tasks.
    pub fn into_automatic(
        self,
        lane: &ComputeLane,
        staging_limit: u64,
    ) -> Result<OverlapArena, String> {
        if self.device != lane.device {
            return Err("compute lane belongs to another device".into());
        }
        let parallel = if staging_limit != 0 && lane.independent() {
            Some(
                self.schedule(true)
                    .unwrap_or_else(|_| self.arena.plan().clone()),
            )
        } else {
            None
        };
        let kernels = self.graph.kernels().collect::<Vec<_>>();
        let selection = super::overlap::automatic::choose(
            &self.graph,
            self.arena.plan(),
            parallel.as_ref(),
            &kernels,
            self.history.as_deref(),
            self.limit,
            staging_limit,
        )?;
        OverlapArena::prepare(
            lane.clone(),
            Some(super::overlap::Backing::Replace(self.arena)),
            &self.graph,
            selection,
            GraphBudget {
                transient: Some(self.limit),
                ..GraphBudget::with_compute(staging_limit)
            },
            None,
        )
    }
    /// Freeze a validated compute region. Each connected component waits
    /// once at its first primary consumer.
    pub fn into_producers(
        self,
        lane: &ComputeLane,
        programs: &[ProducerSpec<'_>],
        staging_limit: u64,
    ) -> Result<OverlapArena, String> {
        if self.device != lane.device {
            return Err("compute lane belongs to another device".into());
        }
        // A fused dispatch keeps the last declaration's pass ID and
        // bindings. Reusing the old WGSL would silently omit its prefix.
        for spec in programs {
            if let Some(kernel) = self.graph.tasks.get(spec.pass).and_then(Task::kernel)
                && kernel != (spec.wgsl, spec.grid)
            {
                return Err("producer does not match compiled kernel".into());
            }
        }
        let versions = self.graph.versions()?;
        let parallel = if lane.independent() && staging_limit != 0 {
            let plan = self
                .schedule(true)
                .unwrap_or_else(|_| self.arena.plan().clone());
            super::overlap::schedule::lift(
                &self.graph,
                &versions,
                &plan,
                programs,
                true,
                self.limit,
            )
            .ok()
        } else {
            None
        };
        let native = parallel.is_some();
        let schedule = match parallel {
            Some(plan) => plan,
            None => super::overlap::schedule::lift(
                &self.graph,
                &versions,
                self.arena.plan(),
                programs,
                false,
                self.limit,
            )?,
        };
        OverlapArena::prepare(
            lane.clone(),
            Some(super::overlap::Backing::Replace(self.arena)),
            &self.graph,
            super::overlap::automatic::Selection {
                plan: schedule,
                async_kernels: programs.to_vec(),
                primary: Vec::new(),
            },
            GraphBudget {
                transient: Some(self.limit),
                ..GraphBudget::with_compute(if native { staging_limit } else { 0 })
            },
            None,
        )
    }
    pub fn import_buffer(&mut self, id: Resource, b: &wgpu::Buffer) -> Result<(), String> {
        self.arena.import_buffer(id, b)
    }
    pub fn import_texture(&mut self, id: Resource, t: &wgpu::Texture) -> Result<(), String> {
        self.arena.import_texture(id, t)
    }
    pub fn settled(&self) -> bool {
        self.stable
    }
    pub fn reverted(&self) -> bool {
        self.reverted
    }
    /// Initial and rewritten GPU spans. Unavailable readings remain absent.
    pub fn medians_ns(&self) -> [Option<u64>; 2] {
        self.measurements
    }
    /// Second largest GPU span in each five-sample window, before and after
    /// rescheduling. Absent if no complete comparison was possible.
    pub fn upper_ns(&self) -> [Option<u64>; 2] {
        self.upper
    }
    /// A separate queue-capable backend can request a plan with explicit waits.
    /// The wgpu encoder below always executes on a single queue.
    pub fn schedule(&self, parallel: bool) -> Result<Plan, String> {
        if !parallel {
            // Never return a plan we just rejected on this execution lane.
            return Ok(self.arena.plan().clone());
        }
        self.propose(parallel)
    }
    fn propose(&self, parallel: bool) -> Result<Plan, String> {
        match &self.history {
            Some(times) => self
                .graph
                .compile_inner(parallel, true, Some((times, self.limit))),
            None => self.graph.compile_packed(parallel, Some(self.limit)),
        }
    }
    fn restore(&mut self) -> Result<(), String> {
        if let Some(old) = self.cancel_replay() {
            self.arena.replace_plan(&self.graph, old)?;
            self.reverted = true;
        }
        if let Some((old, _)) = self.prior.take() {
            self.arena.replace_plan(&self.graph, old)?;
            self.reverted = true;
        }
        self.stable = true;
        self.queries = None;
        Ok(())
    }

    fn evaluate(&mut self) -> Result<(), String> {
        let mut spans: [u64; WINDOW] = std::array::from_fn(|i| self.rows[i].span);
        spans.sort_unstable();
        let span = spans[WINDOW / 2];
        let upper = spans[WINDOW - 2];
        if self.validate_replay(span, upper)? {
            self.rows.clear();
            return Ok(());
        }
        self.upper[usize::from(self.prior.is_some())] = Some(upper);
        if let Some((_, base)) = &self.prior {
            self.measurements[1] = Some(span);
            let losses = spans.iter().filter(|&&ns| ns > *base).count();
            let reject = reject_regression(
                *base,
                span,
                self.upper[0].ok_or("missing baseline GPU window")?,
                upper,
                losses as u32,
                true,
            );
            event(|| {
                serde_json::json!({"type":"schedule_decision","median_ns":self.measurements,
                "upper_ns":self.upper,"losses":losses,"reverted":reject})
            });
            if reject {
                self.restore()?;
            } else {
                self.prior = None;
                self.stable = true;
            }
        } else {
            self.history = Some(
                (0..self.graph.tasks.len())
                    .map(|task| median(std::array::from_fn(|i| self.rows[i].times[task])))
                    .collect(),
            );
            self.measurements[0] = Some(span);
            let plan = self.propose(false)?;
            let original = self.arena.plan();
            if plan
                .passes
                .iter()
                .map(|p| p.index)
                .eq(original.passes.iter().map(|p| p.index))
            {
                self.stable = true;
            } else {
                self.prior = Some((original.clone(), span));
                if self.arena.replace_plan(&self.graph, plan).is_err() {
                    // Physical capabilities may rule out a union of usages.
                    self.prior = None;
                    self.stable = true;
                }
                self.warm = true;
            }
        }
        self.rows.clear();
        if self.stable {
            self.queries = None;
            self.save_schedule();
        }
        Ok(())
    }

    fn poll(&mut self) -> Result<(), String> {
        let Some(rx) = self.pending.as_ref() else {
            return Ok(());
        };
        let _ = self.device.poll(wgpu::PollType::Poll);
        let values = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) if self.age < 120 => {
                self.age += 1;
                return Ok(());
            }
            _ => {
                self.queries = None;
                None
            }
        };
        self.pending = None;
        let Some(row) =
            values.and_then(|v| sample(self.arena.plan(), self.period, self.graph.tasks.len(), &v))
        else {
            self.invalid += 1;
            if self.invalid >= 4 {
                self.restore()?;
            }
            return Ok(());
        };
        self.invalid = 0;
        if self.warm {
            self.warm = false;
            return Ok(());
        }
        self.rows.push(row);
        if self.rows.len() == WINDOW {
            self.evaluate()?;
        }
        Ok(())
    }

    /// Follow the same access and callback rules as Arena::encode. Submit
    /// the resulting encoder in order before starting another frame.
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        mut record: impl FnMut(
            &Scheduled,
            Bindings<'_>,
            &mut wgpu::CommandEncoder,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.stable || !self.load_schedule() {
            return self.arena.encode(encoder, record);
        }
        self.poll()?;
        if self.stable || self.pending.is_some() {
            return self.arena.encode(encoder, record);
        }
        let n = self.arena.plan().passes.len();
        let queries = self
            .queries
            .get_or_insert_with(|| QueryPages::new(&self.device, n));
        let mut i = 0;
        self.arena.encode(encoder, |p, b, enc| {
            queries.stamp(enc, i);
            record(p, b, enc)?;
            queries.stamp(enc, i + 1);
            i += 2;
            Ok(())
        })?;
        self.age = 0;
        self.pending = Some(queries.finish(encoder));
        Ok(())
    }
}
impl FrameGraph {
    /// A single lowering for the timed, reusable and one-shot executors.
    pub(super) fn lower(
        &self,
        _device: &wgpu::Device,
        optimize: bool,
    ) -> Result<std::borrow::Cow<'_, FrameGraph>, String> {
        use std::borrow::Cow;
        if !optimize
            || !self
                .tasks
                .iter()
                .any(|t| matches!(t.program, Some(Program::ReadImage(_))))
        {
            return Ok(Cow::Borrowed(self));
        }
        let mut graph = self.clone();
        if graph.apply_row_plan()? == 0 {
            return Ok(Cow::Borrowed(self));
        }
        #[cfg(xrg_live)]
        {
            graph.fuse_filters(u64::from(FusionCost::budget_for(_device)))?;
        }
        Ok(Cow::Owned(graph))
    }
}
