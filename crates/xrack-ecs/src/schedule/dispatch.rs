use super::*;
use crate::{executor, query::Partition};

enum Work {
    Reader(Arc<Reader>, Arc<World>),
    Query(Arc<Visit>, Partition, u64, Vec<Loan>),
}
struct Job {
    work: Work,
    commands: Commands,
    sample: Option<SystemTiming>,
}
impl Job {
    fn run(&mut self) {
        let start = self.sample.as_ref().map(|_| Instant::now());
        let rows = match &mut self.work {
            Work::Reader(read, world) => {
                read(world, &mut self.commands);
                None
            }
            Work::Query(visit, part, since, loans) => {
                Some(visit(part.borrow(*since), &mut self.commands, false, loans))
            }
        };
        if let (Some(sample), Some(start)) = (&mut self.sample, start) {
            sample.elapsed = start.elapsed();
            sample.started = Some(start);
            sample.worker = Some(std::thread::current().id());
            if let Some((n, batches)) = rows {
                sample.rows = Some(n);
                sample.row_batches = batches;
            }
            sample.commands = self.commands.0.len();
        }
    }
}

impl Schedule {
    pub(super) fn execute(
        &mut self,
        world: &mut World,
        stage: Option<Stage>,
        mut parent: Option<&mut Commands>,
        host: Option<&Handle>,
    ) -> Result<(), ScheduleError> {
        self.validate()?;
        self.enabled.fill(None);
        world.flush_archetypes();
        if self.profiling {
            self.timings.retain(|t| stage.is_some_and(|s| s != t.stage));
        }
        for (wave_id, wave) in self.plan.iter().flatten().enumerate() {
            if stage.is_some_and(|s| s != wave.stage) {
                continue;
            }
            world.prepare_wave(
                self.execution == Execution::Parallel,
                wave.order
                    .iter()
                    .flat_map(|&i| self.nodes[i].run.operation.layout_requests()),
            );
            let mut commands = Commands::default();
            let mut deferred = Vec::new();
            for (batch_id, batch) in wave.batches.iter().enumerate() {
                let indices = &wave.order[batch.range.clone()];
                let sample = |i: usize, name| {
                    self.profiling.then(|| SystemTiming {
                        worker: None,
                        started: None,
                        name,
                        stage: wave.stage,
                        set: self.set_index[i].map(|k| self.sets[k].name),
                        wave: wave_id,
                        batch: batch_id,
                        skipped: false,
                        rows: None,
                        row_batches: 0,
                        commands: 0,
                        elapsed: Duration::ZERO,
                    })
                };
                if batch.complementary {
                    let inputs: Vec<_> = indices
                        .iter()
                        .map(|&i| {
                            self.nodes[i]
                                .run
                                .operation
                                .region()
                                .unwrap_or_else(|| unreachable!())
                        })
                        .collect();
                    if let Some(outputs) = crate::disjoint::execute(
                        world,
                        &inputs,
                        host.or(self.runtime.as_ref()),
                        self.profiling,
                    ) {
                        for (&i, mut out) in indices.iter().zip(outputs) {
                            if let Some(mut timing) = sample(i, self.nodes[i].name) {
                                timing.started = out.started;
                                timing.worker = out.worker;
                                timing.elapsed = out.elapsed;
                                timing.commands = out.commands.0.len();
                                timing.rows = Some(out.count);
                                timing.row_batches = out.parts;
                                if let Some(window) = &mut self.capture {
                                    window.push(timing);
                                }
                                self.timings.push(timing);
                            }
                            self.nodes[i].run.last_run = Cursor::capture(world);
                            if wave.reordered {
                                deferred.push((i, out.commands));
                            } else {
                                commands.append(&mut out.commands);
                            }
                        }
                        continue;
                    }
                }
                if indices.len() > 1
                    && !batch.complementary
                    && indices
                        .iter()
                        .all(|&i| params::ready(world, self.nodes[i].run.operation.resources()))
                    && let Some(handle) = executor::runtime(host.or(self.runtime.as_ref()))
                {
                    let _entered = handle.enter();
                    let make = |i: usize, work| Job {
                        work,
                        commands: Commands::default(),
                        sample: sample(i, self.nodes[i].name),
                    };
                    let mut owner = None;
                    let jobs = if let Some(split) = &batch.split {
                        let mut loans = if indices
                            .iter()
                            .any(|&i| !self.nodes[i].run.operation.resources().is_empty())
                        {
                            let plans: Vec<_> = indices
                                .iter()
                                .map(|&i| self.nodes[i].run.operation.resources())
                                .collect();
                            params::take(world, &plans).into_iter()
                        } else {
                            Vec::new().into_iter()
                        };
                        indices
                            .iter()
                            .zip(split.take(world))
                            .map(|(&i, part)| {
                                let Operation::Query { visit, .. } = &self.nodes[i].run.operation
                                else {
                                    unreachable!()
                                };
                                let since =
                                    self.nodes[i].run.last_run.components.for_world(world.id);
                                make(
                                    i,
                                    Work::Query(
                                        visit.clone(),
                                        part,
                                        since,
                                        loans.next().unwrap_or_default(),
                                    ),
                                )
                            })
                            .collect()
                    } else {
                        let shared = Arc::new(std::mem::take(world));
                        let jobs = indices
                            .iter()
                            .map(|&i| {
                                let Operation::Read(read) = &self.nodes[i].run.operation else {
                                    unreachable!()
                                };
                                make(i, Work::Reader(read.clone(), shared.clone()))
                            })
                            .collect();
                        owner = Some(shared);
                        jobs
                    };
                    let (jobs, failure) = executor::execute(&handle, jobs, Job::run);
                    let mut parts = Vec::new();
                    for (
                        &index,
                        Job {
                            work,
                            commands: mut buffer,
                            sample,
                        },
                    ) in indices.iter().zip(jobs)
                    {
                        if let Work::Query(_, part, _, loans) = work {
                            params::restore(world, loans);
                            parts.push(part);
                        }
                        if let Some(s) = sample {
                            if let Some(window) = &mut self.capture {
                                window.push(s)
                            }
                            self.timings.push(s);
                        }
                        if wave.reordered {
                            deferred.push((index, buffer));
                        } else {
                            commands.append(&mut buffer);
                        }
                    }
                    if let Some(split) = &batch.split {
                        split.restore(world, &mut parts);
                    }
                    if let Some(shared) = owner {
                        *world = Arc::try_unwrap(shared)
                            .unwrap_or_else(|_| unreachable!("all reader jobs joined"));
                    }
                    if let Some(failure) = failure {
                        std::panic::resume_unwind(failure);
                    }
                    // Every query reads disjoint or shared inputs. Advance
                    // only after the whole batch succeeds, before commands.
                    for &i in indices {
                        self.nodes[i].run.last_run = Cursor::capture(world);
                    }
                    continue;
                }
                for &i in indices {
                    let node = &mut self.nodes[i];
                    let mut timing = sample(i, node.name);
                    let start = timing.as_ref().map(|_| Instant::now());
                    let mut local = Commands::default();
                    let buffer = if wave.reordered {
                        &mut local
                    } else {
                        &mut commands
                    };
                    let before = buffer.0.len();
                    let enabled = self.set_index[i].is_none_or(|k| {
                        *self.enabled[k].get_or_insert_with(|| {
                            self.sets[k]
                                .condition
                                .as_ref()
                                .is_none_or(|guard| guard(world))
                        })
                    });
                    let outcome = if enabled {
                        node.run.run(
                            world,
                            buffer,
                            self.execution,
                            host.or(self.runtime.as_ref()),
                        )
                    } else {
                        Outcome::Skipped
                    };
                    if let (Some(mut t), Some(start)) = (timing.take(), start) {
                        t.elapsed = start.elapsed();
                        t.started = Some(start);
                        t.worker = Some(std::thread::current().id());
                        t.commands = buffer.0.len().saturating_sub(before);
                        match outcome {
                            Outcome::Skipped => t.skipped = true,
                            Outcome::Ran(Some((rows, batches))) => {
                                t.rows = Some(rows);
                                t.row_batches = batches;
                            }
                            Outcome::Ran(None) => {}
                        }
                        if let Some(window) = &mut self.capture {
                            window.push(t)
                        }
                        self.timings.push(t);
                    }
                    if wave.reordered {
                        deferred.push((i, local));
                    }
                }
            }
            deferred.sort_unstable_by_key(|(index, _)| *index);
            for (_, mut buffer) in deferred {
                commands.append(&mut buffer);
            }
            if let Some(outer) = parent.as_deref_mut() {
                // QueryBatch has no dependency waves, and structural edits
                // must remain invisible until its enclosing wave succeeds.
                outer.append(&mut commands);
            } else {
                commands.apply(world);
                world.flush_archetypes();
            }
        }
        Ok(())
    }
}
