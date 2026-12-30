//! Record complete graphics groups or whole queue intervals in parallel.
//! Jobs share immutable pipelines and bindings. Only the caller submits.
use super::*;
use intervals::Packet;
use std::{cell::RefCell, collections::VecDeque, sync::Arc, time::Instant};

type CostCache = VecDeque<((u64, usize), Arc<workers::Costs>)>;
thread_local! {static COSTS:RefCell<CostCache>=const{RefCell::new(VecDeque::new())};}

pub(super) struct Recorder {
    // Primary jobs are indivisible merged groups. A compute interval is
    // indivisible because it owns the split encoders and first-use waits.
    units: Vec<Range<usize>>,
    primary: bool,
    costs: Arc<workers::Costs>,
}

impl Recorder {
    pub fn new(
        arena: &Arena,
        intervals: &[Interval],
        programs: &managed::Programs,
        signature: u64,
    ) -> Self {
        let primary = intervals.iter().all(|r| r.producers.is_empty());
        let mut units = Vec::new();
        if primary {
            let mut start = 0;
            for (i, pass) in arena.plan().passes.iter().enumerate() {
                if !programs.deferred(pass.index) {
                    units.push(start..i + 1);
                    start = i + 1;
                }
            }
        } else {
            units.extend(intervals.iter().map(|r| r.range.clone()));
        }
        let key = (
            crate::scene3d::xrs_profile::hash((signature, primary, &units)),
            units.len(),
        );
        let costs = COSTS.with_borrow_mut(|cache| {
            let entry = cache
                .iter()
                .position(|s| s.0 == key)
                .and_then(|i| cache.remove(i))
                .unwrap_or_else(|| (key, Arc::new(workers::Costs::new(units.len()))));
            let costs = entry.1.clone();
            cache.truncate(31);
            cache.push_front(entry);
            costs
        });
        Self {
            units,
            primary,
            costs,
        }
    }
    pub fn run(
        &self,
        width: usize,
        arena: &Arena,
        owner: Option<&Arc<heap::Ownership>>,
        queries: Option<&crate::viewport_gpu_timing::QueryPages>,
        record: impl Fn(&Scheduled, Bindings<'_>, &mut wgpu::CommandEncoder) -> Result<(), String>
        + Sync,
        wave: impl Fn(usize) -> Result<Packet, String> + Sync,
    ) -> Result<(Vec<Packet>, usize), String> {
        let wall = Instant::now();
        let plan = self.costs.schedule(width);
        let ranges = &plan.ranges;
        if ranges.is_empty() {
            return Err("no managed recording work".into());
        }
        let trace = workers::Timeline::new(wall, ranges.len());
        let chunks = workers::prepare_parallel(ranges.len(), |id| {
            let _span = trace.as_ref().map(|t| t.begin(id));
            let range = ranges[id].clone();
            let mut packets = Vec::new();
            if self.primary {
                let mut encoder = heap::Encoder::new(&arena.device, owner);
                if id == 0
                    && let Some(clock) = queries
                {
                    clock.stamp(&mut encoder, 0);
                }
                for n in range {
                    let start = Instant::now();
                    encoder.record(arena, self.units[n].clone(), &record)?;
                    self.costs.observe(n, start.elapsed().as_nanos() as u64);
                }
                let primary = if id + 1 == ranges.len() {
                    queries.map(|q| {
                        q.stamp(&mut encoder, 1);
                        q.finish(&mut encoder)
                    })
                } else {
                    None
                };
                packets.push(Packet {
                    first: encoder.finish(),
                    primary,
                    #[cfg(all(
                        target_arch = "x86_64",
                        any(target_os = "windows", target_os = "linux")
                    ))]
                    prelude: Vec::new(),
                    #[cfg(all(
                        target_arch = "x86_64",
                        any(target_os = "windows", target_os = "linux")
                    ))]
                    joins: Vec::new(),
                });
            } else {
                for n in range {
                    let start = Instant::now();
                    packets.push(wave(n)?);
                    self.costs.observe(n, start.elapsed().as_nanos() as u64);
                }
            }
            Ok(packets)
        })?;
        let ns = wall.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
        self.costs.finish(&plan, ns);
        if let Some(trace) = trace {
            trace.report(
                "recording",
                if self.primary {
                    "physical groups"
                } else {
                    "compute intervals"
                },
                |i| {
                    let r = &ranges[i];
                    [self.units[r.start].start, self.units[r.end - 1].end]
                },
                &[],
            );
        }
        Ok((chunks.into_iter().flatten().collect(), ranges.len()))
    }
}
