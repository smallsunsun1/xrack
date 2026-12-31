//! One ordered handoff for the synchronous and window-worker submission
//! paths. All prior stages and the prefix of the original scene encoder
//! must reach the queue before a branch can snapshot any of their outputs.
use super::*;
use crate::render_graph::Submission;
pub(super) struct Split {
    pub start: usize,
    pub after: usize,
    pub label: &'static str,
    pub key: Key,
    pub program: Box<Program>,
    pub bodies: Vec<Body>,
    pub graphics: usize,
    pub compute: usize,
    pub clear: Option<usize>,
    pub copy: Option<usize>,
    pub consumer: Option<usize>,
    pub producers: Vec<usize>,
    pub raster: usize,
}

impl Split {
    fn issue(&mut self, policy: QueuePolicy) -> Result<(), String> {
        let program = &mut self.program;
        let mut draw = Some(self.bodies[self.graphics].duplicate());
        let mut clear = self.clear.map(|i| self.bodies[i].duplicate());
        let mut tail = if let Some(index) = self.copy {
            Some(self.bodies[index].duplicate())
        } else if program.tail.is_some() {
            Some(self.bodies[self.compute].after_first_grid()?)
        } else {
            None
        };
        program.arena.submit(policy, |p, _, e| {
            let body = if p.index == program.graphics {
                draw.take()
            } else if Some(p.index) == program.clear {
                clear.take()
            } else if Some(p.index) == program.tail {
                tail.take()
            } else {
                None
            };
            body.ok_or_else(|| format!("unexpected scene callback {}", p.name))?
                .record(e);
            Ok(())
        })?;
        Ok(())
    }
    fn submit(
        mut self,
        cx: &Context,
        plan: &Plan,
        queue: &wgpu::Queue,
        report: Option<&mut Plan>,
    ) -> u64 {
        if let Err(reason) = self.issue(cx.runtime.policy) {
            // Only fully overwriting, private branches are admitted. The
            // recorded primary bodies still own all original inputs. No
            // extension callbacks, partial draws or readbacks may be retried.
            let mut encoder = cx.lane.device.create_command_encoder(&Default::default());
            for body in self.bodies {
                body.record(&mut encoder);
            }
            queue.submit([encoder.finish()]);
            cx.cache(|c| {
                c.stats.rejected += 1;
                c.stats.primary += 1;
            });
            event(|| {
                serde_json::json!({"type":"scene_queue","plan_key":plan.trace_key(),
                "producer":self.label,"packet":self.start,"independent":false,
                "tasks":self.producers,"reason":reason})
            });
            tracing::warn!(%reason,"using original scene commands after a queue failure");
            return 0;
        }
        let arena = &mut self.program.arena;
        let independent = arena.used_independent();
        if let Some(frame) = report {
            frame.scene_assignment(&self.producers, self.raster, self.consumer, independent);
        }
        let (input, output) = if independent {
            arena.transfer_bytes()
        } else {
            (0, 0)
        };
        cx.cache(|c| {
            c.stats.independent += u64::from(independent);
            c.stats.primary += u64::from(!independent);
            c.stats.transfer_bytes = c
                .stats
                .transfer_bytes
                .saturating_add(input.saturating_add(output));
            c.stats.last_medians_ns = arena.medians_ns();
            c.stats.last_preferred = arena.preferred();
        });
        event(|| {
            serde_json::json!({"type":"scene_queue","plan_key":plan.trace_key(),
            "producer":self.label,"packet":self.start,"after_buffer":self.after,
            "independent":independent,"graphics":self.raster,
            "compute":self.producers,"dispatches":self.program.kernels.len(),
            "consumer":self.consumer,
            "upload_bytes":input,"return_bytes":output,
            "private_bytes":arena.private_bytes(),"preferred":format!("{:?}",arena.preferred()),
            "medians_ns":arena.medians_ns(),"settled":arena.settled()})
        });
        arena.release_scene(&self.program.inputs);
        cx.restore(self.key, Slot::Ready(self.program));
        input.saturating_add(output)
    }
}

impl PreparedSubmission {
    pub(crate) fn submit(
        mut self,
        batch: Submission,
        queue: &wgpu::Queue,
        tail: [Option<wgpu::CommandBuffer>; 2],
    ) -> wgpu::SubmissionIndex {
        let mut execution = std::mem::take(&mut self.execution);
        let mask = batch.mask();
        if execution.pending.is_empty() && execution.locations.is_empty() {
            execution.publish(self.planned());
            let commands = batch.command_stream(self.order(mask));
            return queue.submit(
                commands
                    .map(|(_, cmd)| cmd)
                    .chain(tail.into_iter().flatten()),
            );
        }
        let commands = batch.command_stream(self.stage_order(mask, false));
        let mut report = self.planned().filter(|_| capturing()).cloned();
        let mut prefix = Vec::new();
        let mut offset = 0;
        // The admission test reserves worst-case traffic. A primary
        // calibration or a busy queue may ultimately make no copies.
        let mut copied = 0u64;
        let mut leases = Vec::new();
        let location = execution.stage.unwrap_or(Stage::Scene);
        for (stage, cmd) in commands {
            prefix.push(cmd);
            if stage == location {
                offset += 1;
                if execution
                    .locations
                    .front()
                    .is_some_and(|(_, after, _)| *after + execution.prefix == offset)
                    && let Some((_, _, marker)) = execution.locations.pop_front()
                {
                    queue.submit(prefix.drain(..));
                    match marker.issue(queue) {
                        Ok(guard) => leases.push(guard),
                        Err(error) => {
                            // A failed native barrier invalidates the whole
                            // suffix. Never execute a draw with stale ownership.
                            tracing::error!(%error,"viewport activation failed");
                            event(|| serde_json::json!({"type":"submission_error","reason":error}));
                            let index = queue.submit([]);
                            queue.on_submitted_work_done(move || drop(leases));
                            return index;
                        }
                    }
                }
                if execution
                    .pending
                    .front()
                    .is_some_and(|p| p.after + execution.prefix == offset)
                    && let Some(split) = execution.pending.pop_front()
                {
                    let (Some(cx), Some(graph)) = (&execution.context, self.planned()) else {
                        unreachable!("a split requires its original layout")
                    };
                    queue.submit(prefix.drain(..));
                    copied = copied.saturating_add(split.submit(cx, graph, queue, report.as_mut()));
                }
            }
        }
        assert!(
            execution.pending.is_empty() && execution.locations.is_empty(),
            "scene fork lost its encoder boundary"
        );
        let index = queue.submit(prefix.into_iter().chain(tail.into_iter().flatten()));
        // The display job may be the last reader. Keep leases through
        // every registered stage and the caller's optional presentation tail.
        if !leases.is_empty() {
            queue.on_submitted_work_done(move || drop(leases));
        }
        execution.memory.transfer_bytes = copied;
        execution.publish(self.planned());
        if let (Some(report), Some(graph)) = (report, self.planned()) {
            event(|| {
                serde_json::json!({"type":"scene_submission","plan_key":graph.trace_key(),
                "submitted_key":report.trace_key(),"mask":mask,"planned_mask":self.mask})
            });
            observe(
                if mask == self.mask {
                    "submission"
                } else {
                    "scene submission"
                },
                &report,
            );
        }
        index
    }
}

impl Plan {
    /// The cached primary declaration never owns a measured queue decision.
    /// Project submitted work back into the captured logical view. Interval
    /// timing and private snapshots remain on the queue submission itself.
    fn scene_assignment(
        &mut self,
        producers: &[usize],
        graphics: usize,
        consumer: Option<usize>,
        independent: bool,
    ) {
        if let Some(consumer) = consumer
            && let Some(join) = self.passes.iter().position(|p| p.index == consumer)
            && let Some(draw) = self.passes.iter().position(|p| p.index == graphics)
            && draw > join
        {
            self.passes[join..=draw].rotate_right(1);
        }
        for p in &mut self.passes {
            if producers.contains(&p.index) {
                p.on_compute = independent;
            }
        }
        let lanes = self
            .passes
            .iter()
            .filter_map(|p| p.on_compute.then_some(p.index))
            .collect::<BTreeSet<_>>();
        for life in self.resources.iter_mut().flatten() {
            life.first = usize::MAX;
            life.last = 0;
        }
        let count = self.passes.len();
        for (pos, p) in self.passes.iter_mut().enumerate() {
            p.waits = p
                .dependencies
                .iter()
                .copied()
                .filter(|i| lanes.contains(i) != p.on_compute)
                .collect();
            for u in &p.uses {
                if let Some(life) = &mut self.resources[u.resource.0] {
                    life.first = life.first.min(pos);
                    life.last = if life.exported { count } else { pos };
                }
            }
        }
    }
}
