//! GPU-guided rescheduling of an immutable RDG. Only the renderer-owned
//! timestamps feed the history. Every candidate returns through place() for
//! barrier construction, queue fences and lifetime validation.
use super::*;
use std::sync::mpsc;
#[cfg(test)]
mod tests;

/// Estimated queue completion, allocated bytes and byte-nanoseconds of live
/// data. A single queue has constant total work, so packing breaks that tie.
pub(super) fn cost(plan: &Plan, times: &[u64], parallel: bool) -> (u64, u64, u128) {
    let mut finish = vec![0u64; times.len()];
    let mut queues = [0u64; 2];
    let mut spans = Vec::with_capacity(plan.passes.len());
    for p in &plan.passes {
        let lane = usize::from(parallel && p.pipe == Pipe::Compute);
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
    pub(super) fn critical_order(
        &self,
        live: &[usize],
        edges: &[BTreeSet<usize>],
        times: &[u64],
    ) -> Option<Vec<usize>> {
        if !(2..=64).contains(&live.len()) {
            return None;
        }
        let mut rank = vec![0u64; times.len()];
        for &i in live.iter().rev() {
            rank[i] = rank[i].saturating_add(times[i]);
            for &j in &edges[i] {
                rank[j] = rank[j].max(rank[i]);
            }
        }
        let mut done = vec![false; times.len()];
        let mut order = Vec::with_capacity(live.len());
        let mut remaining = live;
        while !remaining.is_empty() {
            // Retain both sides of every externally visible side effect.
            let n = remaining
                .iter()
                .position(|&i| {
                    let p = &self.tasks[i];
                    p.keep
                        || p.uses
                            .iter()
                            .any(|u| u.access.writes() && self.resources[u.resource.0].imported)
                })
                .unwrap_or(remaining.len())
                .max(1);
            for _ in 0..n {
                let &next = remaining[..n]
                    .iter()
                    .filter(|&&i| !done[i] && edges[i].iter().all(|&j| done[j]))
                    .max_by_key(|&&i| (rank[i], std::cmp::Reverse(i)))?;
                done[next] = true;
                order.push(next);
            }
            remaining = &remaining[n..];
        }
        Some(order)
    }
}

pub(super) struct Queries {
    pub(super) set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
}
impl Queries {
    pub(super) fn new(d: &wgpu::Device, n: usize) -> Self {
        let buffer = |usage| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("RDG profile"),
                size: n as u64 * 16,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            set: d.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("RDG passes"),
                ty: wgpu::QueryType::Timestamp,
                count: 2 * n as u32,
            }),
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            read: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
        }
    }
    pub(super) fn finish(
        &self,
        encoder: &mut wgpu::CommandEncoder,
    ) -> mpsc::Receiver<Option<Vec<u64>>> {
        let size = self.read.size();
        encoder.resolve_query_set(&self.set, 0..(size / 8) as u32, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, size);
        let b = self.read.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        encoder.map_buffer_on_submit(&self.read, wgpu::MapMode::Read, 0..size, move |result| {
            let row = if result.is_ok() {
                let v = b.slice(..).get_mapped_range().ok().map(|v| {
                    v.as_chunks::<8>()
                        .0
                        .iter()
                        .copied()
                        .map(u64::from_ne_bytes)
                        .collect()
                });
                b.unmap();
                v
            } else {
                None
            };
            let _ = tx.try_send(row);
        });
        rx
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
    queries: Option<Queries>,
    pending: Option<mpsc::Receiver<Option<Vec<u64>>>>,
    age: u8,
    invalid: u8,
    period: f32,
    rows: Vec<Row>,
    history: Option<Vec<u64>>,
    prior: Option<(Plan, u64)>,
    stable: bool,
    warm: bool,
    measurements: [Option<u64>; 2],
    reverted: bool,
}

impl TimedArena {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        graph: &FrameGraph,
        limit: Option<u64>,
    ) -> Result<Self, String> {
        let mut arena_plan = graph.compile(false)?;
        let limit = limit.unwrap_or(arena_plan.allocated_bytes);
        if arena_plan.allocated_bytes > limit {
            arena_plan = graph.compile_packed(false, Some(limit))?;
        }
        let supported = adaptive()
            && device.features().contains(
                wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS | wgpu::Features::TIMESTAMP_QUERY,
            )
            && (2..=64).contains(&arena_plan.passes.len());
        let arena = Arena::allocate(device, graph, arena_plan)?;
        Ok(Self {
            arena,
            graph: graph.clone(),
            device: device.clone(),
            limit,
            period: queue.get_timestamp_period(),
            queries: None,
            pending: None,
            age: 0,
            invalid: 0,
            rows: Vec::new(),
            history: None,
            prior: None,
            stable: !supported,
            warm: true,
            measurements: [None; 2],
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
                groups,
            }],
            staging_limit,
        )
    }
    /// Freeze a batch of independent compute roots. Each producer writes a
    /// separate buffer. One rendezvous precedes the first dependent pass.
    pub fn into_producers(
        self,
        lane: &ComputeLane,
        programs: &[ProducerSpec<'_>],
        staging_limit: u64,
    ) -> Result<OverlapArena, String> {
        if self.device != lane.device {
            return Err("compute lane belongs to another device".into());
        }
        let parallel = (lane.independent() && staging_limit != 0)
            .then(|| self.schedule(true).ok())
            .flatten()
            .filter(|plan| {
                programs.iter().all(|spec| {
                    plan.passes
                        .iter()
                        .take(programs.len())
                        .any(|p| p.index == spec.pass)
                        && plan.passes.iter().any(|p| p.waits.contains(&spec.pass))
                })
            });
        OverlapArena::prepare(
            lane.clone(),
            self.arena,
            self.graph,
            parallel,
            programs,
            staging_limit,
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
        if let Some((old, _)) = self.prior.take() {
            self.arena.replace_plan(&self.graph, old)?;
            self.reverted = true;
        }
        self.stable = true;
        self.queries = None;
        Ok(())
    }

    fn evaluate(&mut self) -> Result<(), String> {
        let span = median(std::array::from_fn(|i| self.rows[i].span));
        if let Some((_, base)) = &self.prior {
            self.measurements[1] = Some(span);
            if span > *base + 2000.max(*base / 20)
                && self.rows.iter().filter(|r| r.span > *base).count() >= 4
            {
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
        if self.stable {
            return self.arena.encode(encoder, record);
        }
        self.poll()?;
        if self.stable || self.pending.is_some() {
            return self.arena.encode(encoder, record);
        }
        let n = self.arena.plan().passes.len();
        let queries = self
            .queries
            .get_or_insert_with(|| Queries::new(&self.device, n));
        let mut i = 0;
        self.arena.encode(encoder, |p, b, enc| {
            enc.write_timestamp(&queries.set, i);
            record(p, b, enc)?;
            enc.write_timestamp(&queries.set, i + 1);
            i += 2;
            Ok(())
        })?;
        self.age = 0;
        self.pending = Some(queries.finish(encoder));
        Ok(())
    }
}
