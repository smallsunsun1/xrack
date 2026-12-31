//! Verified compute branches inside an ordinary scene submission.
//! A branch leases a retained executor only while its captures are bound.
//! A cache entry contains GPU scratch and retired timings, never scene handles.
use super::*;
use crate::viewport_gpu_timing::deferred::{Body, Packet, Producer};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

mod program;
mod submit;
pub(crate) use program::{Call, Input, Purpose, Request};
use program::{Key, Program, Slot};
use submit::Split;

/// Counts are per renderer and include synchronous offscreen submissions
/// and window work recorded on its render thread.
#[derive(Debug, Default, Clone, Copy)]
pub struct SceneQueueStats {
    pub candidates: u64,
    pub independent: u64,
    pub primary: u64,
    pub rejected: u64,
    pub transfer_bytes: u64,
    pub measurements: u64,
    pub overlap_samples: u64,
    pub max_overlap_ns: u64,
    pub last_sample: Option<QueueSample>,
    pub last_medians_ns: [Option<u64>; 3],
    pub last_preferred: QueuePolicy,
}

#[derive(Default)]
struct Cache {
    programs: VecDeque<(Key, Slot)>,
    stats: SceneQueueStats,
    memory: SceneMemory,
}
#[derive(Clone, Default)]
pub(crate) struct Runtime {
    cache: Arc<Mutex<Cache>>,
    policy: QueuePolicy,
    budget: GraphBudget,
}

impl crate::Renderer {
    /// Set targets for renderer-owned scene storage. The primary image
    /// remains correct even when mandatory resources exceed a target.
    /// Additional compute storage and transfer allowances are hard caps.
    pub fn set_scene_budget(&mut self, budget: GraphBudget) {
        if budget != self.scene_queue.budget {
            self.scene_queue.trim();
            self.scene_queue.budget = budget;
        }
    }
    pub fn scene_budget(&self) -> GraphBudget {
        self.scene_queue.budget
    }
    /// Last submitted view group. Read after the worker completion callback.
    pub fn scene_memory(&self) -> SceneMemory {
        self.scene_queue
            .cache
            .lock()
            .map(|s| s.memory)
            .unwrap_or_default()
    }
    /// Change the policy for subsequently prepared views. A forced split
    /// still needs a supported device and a complete, independent branch.
    pub fn set_scene_queue_policy(&mut self, policy: QueuePolicy) {
        self.scene_queue.policy = policy;
    }
    pub fn scene_queue_stats(&self) -> SceneQueueStats {
        self.scene_queue
            .cache
            .lock()
            .map(|s| s.stats)
            .unwrap_or_default()
    }
    pub fn scene_queue_policy(&self) -> QueuePolicy {
        self.scene_queue.policy
    }
}

impl Runtime {
    pub(crate) fn enabled(&self, lane: &ComputeLane) -> bool {
        adaptive()
            && self.policy != QueuePolicy::Serial
            && self.budget.compute != 0
            && lane.independent()
            && (self.policy != QueuePolicy::Auto
                || lane.device.features().contains(
                    wgpu::Features::TIMESTAMP_QUERY
                        | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
                ))
    }
    pub(crate) fn trim(&mut self) {
        self.cache = Default::default();
    }
}

#[derive(Clone)]
struct Context {
    lane: ComputeLane,
    runtime: Runtime,
}

#[derive(Default)]
pub(in crate::rdg) struct Execution {
    context: Option<Context>,
    pending: VecDeque<Split>,
    memory: SceneMemory,
    locations: VecDeque<(usize, usize, Box<Activation>)>,
    stage: Option<Stage>,
    prefix: usize,
}

impl PreparedSubmission {
    pub(crate) fn scene_position(&mut self, stage: Stage, native_prefix: bool) {
        self.execution.stage = Some(stage);
        self.execution.prefix = if native_prefix { 2 } else { 0 };
    }
    pub(crate) fn enable_queue(&mut self, lane: &ComputeLane, runtime: &Runtime) {
        if self.window_order().is_some_and(|w| w.scene.is_some()) {
            self.execution.context = Some(Context {
                lane: lane.clone(),
                runtime: runtime.clone(),
            });
        }
    }
}
impl Context {
    fn cache<T>(&self, visit: impl FnOnce(&mut Cache) -> T) -> T {
        let mut cache = self.runtime.cache.lock().unwrap_or_else(|p| p.into_inner());
        visit(&mut cache)
    }
    fn restore(&self, key: Key, slot: Slot) {
        self.cache(|cache| {
            // Keep the retained budget bounded even when a view repeatedly
            // resizes or an old worker finishes after its replacement.
            cache.programs.retain(|(old, _)| *old != key);
            cache.programs.push_front((key, slot));
            cache.programs.truncate(6);
        });
    }
    fn acquire(
        &self,
        key: &Key,
        inputs: &[Input],
        memory: &mut SceneMemory,
    ) -> Result<Option<Box<Program>>, String> {
        let policy = self.runtime.policy;
        let budget = self.runtime.budget;
        let (room, traffic) = memory.available(budget);
        if room == 0 || traffic == 0 || key.minimum_bytes() > room {
            memory.limited += 1;
            return Err("frame storage budget".into());
        }
        let slot = self.cache(|cache| {
            let i = cache.programs.iter().position(|(k, _)| k == key)?;
            cache.programs.remove(i).map(|(_, program)| program)
        });
        // One-off thumbnails and continually changing views pay no queue
        // construction cost. Repeated shapes are compared with native timing.
        let mut program = match slot {
            None if policy == QueuePolicy::Auto => {
                self.restore(key.clone(), Slot::Cold);
                return Ok(None);
            }
            Some(Slot::Rejected(error)) => {
                self.restore(key.clone(), Slot::Rejected(error.clone()));
                return Err(error);
            }
            Some(Slot::Ready(p)) => p,
            _ => match key.compile(
                &self.lane,
                GraphBudget {
                    compute: room,
                    ..budget
                },
            ) {
                Ok(p) => Box::new(p),
                Err(e) => {
                    if room == u64::MAX {
                        self.restore(key.clone(), Slot::Rejected(e.clone()));
                    }
                    return Err(e);
                }
            },
        };
        let last = program.arena.poll_scene();
        if let Some(sample) = last {
            self.cache(|c| {
                c.stats.last_sample = Some(sample);
                c.stats.measurements += 1;
                c.stats.overlap_samples += u64::from(sample.overlap_ns != 0);
                c.stats.max_overlap_ns = c.stats.max_overlap_ns.max(sample.overlap_ns);
                c.stats.last_medians_ns = program.arena.medians_ns();
                c.stats.last_preferred = program.arena.preferred();
            });
        }
        if policy == QueuePolicy::Auto && !program.arena.scene_trial() {
            self.restore(key.clone(), Slot::Ready(program));
            return Ok(None);
        }
        let (upload, download) = program.arena.transfer_bytes();
        let transfer = upload.saturating_add(download);
        if !memory.admit(budget, program.arena.private_bytes(), transfer) {
            return Err("frame compute or copy budget".into());
        }
        if let Err(e) = program.bind(inputs) {
            memory.compute_bytes -= program.arena.private_bytes();
            memory.transfer_bytes -= transfer;
            program.arena.release_scene(&program.inputs);
            self.restore(key.clone(), Slot::Ready(program));
            return Err(e);
        }
        Ok(Some(program))
    }
}
impl Execution {
    pub(super) fn claim(&mut self, packets: &mut [Packet]) {
        // With no compiled shape, each packet finishes one command buffer.
        // Worker batches replace the offsets with their actual buffer counts.
        for (i, p) in packets.iter_mut().enumerate() {
            if let Some(marker) = p.take_activation() {
                self.locations.push_back((i, i + 1, marker));
            }
        }
    }
    fn publish(&mut self, plan: Option<&Plan>) {
        let Some(cx) = &self.context else { return };
        let mut memory = self.memory;
        let budget = cx.runtime.budget;
        memory.available(budget);
        cx.cache(|s| {
            let mut room = budget.compute.min(
                budget
                    .total
                    .unwrap_or(u64::MAX)
                    .saturating_sub(memory.primary()),
            );
            if room != u64::MAX {
                s.programs.retain(|(_, slot)| {
                    let Slot::Ready(v) = slot else { return true };
                    let n = v.arena.private_bytes();
                    if n > room {
                        return false;
                    }
                    room -= n;
                    true
                });
            }
            s.memory = memory;
        });
        event(|| {
            serde_json::json!({"type":"scene_memory","plan_key":plan.map(Plan::trace_key),"memory":memory.json(),
            "transient_target":budget.transient,"total_target":budget.total,"compute_limit":budget.compute,"transfer_limit":budget.transfer})
        });
    }
    pub(super) fn prepare(
        &mut self,
        graph: &Plan,
        regions: &[Option<usize>],
        links: &[(usize, usize)],
        packets: &mut [Packet],
    ) {
        let Some(cx) = self.context.as_ref() else {
            return;
        };
        self.memory = graph.memory();
        for (_, _, marker) in &self.locations {
            marker.charge(&mut self.memory);
        }
        for i in 0..packets.len() {
            let Some(request) = packets[i].request() else {
                continue;
            };
            let label = request.label();
            cx.cache(|cache| cache.stats.candidates += 1);
            let result = request.prepare(cx, graph, regions, links, packets, i, &mut self.memory);
            match result {
                Ok(Some(split)) => self.pending.push_back(split),
                other => {
                    let error = other.err();
                    cx.cache(|c| {
                        c.stats.primary += 1;
                        c.stats.rejected += u64::from(error.is_some());
                    });
                    event(|| {
                        serde_json::json!({"type":"scene_queue","plan_key":graph.trace_key(),
                        "producer":label,"packet":i,"independent":false,
                        "tasks":links.iter().filter_map(|&(slot,id)|(slot==i).then_some(id)).collect::<Vec<_>>(),
                        "reason":error.as_deref().unwrap_or("sampling or retained primary")})
                    });
                }
            }
        }
    }
    pub(super) fn cut(&mut self, index: usize, offset: usize) {
        if let Some((_, after, _)) = self.locations.iter_mut().find(|(i, _, _)| *i == index) {
            *after = offset;
        }
        if let Some(split) = self.pending.iter_mut().find(|s| s.start == index) {
            split.after = offset;
        }
    }
}
