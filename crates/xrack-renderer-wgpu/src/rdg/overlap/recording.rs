//! Record complete graphics groups or whole queue intervals in parallel.
//! Jobs share immutable pipelines and bindings. Only the caller submits.
use super::*;
use intervals::Packet;
use std::{cell::RefCell, collections::VecDeque, sync::Arc, time::Instant};

type CostCache = VecDeque<((u64, usize), Arc<workers::Costs>)>;
thread_local! {static COSTS:RefCell<CostCache>=const{RefCell::new(VecDeque::new())};}

pub(super) struct Recorder {
    // Schedule whole intervals when several are available. Within a
    // single fork, use the physical groups before its first join.
    units: Vec<Range<usize>>,
    primary: bool,
    window: bool,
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
        let window =
            !primary && intervals.len() == 1 && intervals[0].cut > intervals[0].region.end + 1;
        let mut units = Vec::new();
        if primary || window {
            let range = if window {
                intervals[0].region.end..intervals[0].cut
            } else {
                0..arena.plan().passes.len()
            };
            let mut start = range.start;
            for i in range {
                let pass = &arena.plan().passes[i];
                if !programs.deferred(pass.index) {
                    units.push(start..i + 1);
                    start = i + 1;
                }
            }
        } else {
            units.extend(intervals.iter().map(|r| r.range.clone()));
        }
        let key = (
            crate::scene3d::xrs_profile::hash((signature, primary, window, &units)),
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
            window,
            costs,
        }
    }
    pub fn run(
        &self,
        width: usize,
        frame: intervals::Recording<'_>,
        intervals: &[Interval],
        record: impl Fn(&Scheduled, Bindings<'_>, &mut wgpu::CommandEncoder) -> Result<(), String>
        + Sync,
    ) -> Result<(Vec<Packet>, usize), String> {
        let arena = frame.arena;
        let owner = frame.timeline;
        let queries = frame.queries;
        let wall = Instant::now();
        let plan = self.costs.schedule(width);
        let ranges = &plan.ranges;
        if ranges.is_empty() {
            return Err("no managed recording work".into());
        }
        let trace = workers::Timeline::new(wall, ranges.len());
        let encode = |encoder: &mut heap::Encoder<'_>, range: Range<usize>| -> Result<(), String> {
            for n in range {
                let start = Instant::now();
                encoder.record(arena, self.units[n].clone(), &record)?;
                self.costs.observe(n, start.elapsed().as_nanos() as u64);
            }
            Ok(())
        };
        let packets = if self.window {
            let record_window = |encoder: &mut heap::Encoder<'_>| -> Result<bool, String> {
                if ranges.len() == 1 {
                    let _span = trace.as_ref().map(|t| t.begin(0));
                    encode(encoder, ranges[0].clone())?;
                } else {
                    let chunks = workers::prepare_parallel(ranges.len(), |id| {
                        let _span = trace.as_ref().map(|t| t.begin(id));
                        let mut chunk = heap::Encoder::new(&arena.device, owner);
                        encode(&mut chunk, ranges[id].clone())?;
                        Ok(chunk.finish())
                    })?;
                    encoder.append(chunks)?;
                }
                Ok(true)
            };
            vec![intervals[0].record(frame, 0, record_window, &record)?]
        } else {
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
                    encode(&mut encoder, range)?;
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
                        packets.push(intervals[n].record(frame, n, |_| Ok(false), &record)?);
                        self.costs.observe(n, start.elapsed().as_nanos() as u64);
                    }
                }
                Ok(packets)
            })?;
            chunks.into_iter().flatten().collect()
        };
        let ns = wall.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
        self.costs.finish(&plan, ns);
        if let Some(trace) = trace {
            trace
                .bind(arena.plan(), |i| {
                    let r = &ranges[i];
                    let indices = self.units[r.start].start..self.units[r.end - 1].end;
                    arena.plan().passes[indices]
                        .iter()
                        .map(|p| p.index)
                        .collect()
                })
                .report(
                    "recording",
                    if self.primary {
                        "physical groups"
                    } else if self.window {
                        "graphics inside compute fork"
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
        Ok((packets, ranges.len()))
    }
}
