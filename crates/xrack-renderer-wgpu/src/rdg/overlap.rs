//! One private, dependency-free compute root may run alongside an independent
//! graphics prefix. All recording finishes before either queue is submitted.
use super::*;
mod direct;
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
}

#[derive(Clone, Copy, Debug)]
pub struct QueueSample {
    pub independent: bool,
    pub gpu_ns: u64,
    pub compute_ns: u64,
    pub graphics_ns: u64,
    /// Intersection of timestamp intervals. Includes any GPU stalls.
    pub overlap_ns: u64,
}

fn sample(values: &[u64], native: Option<[u64; 3]>, period: f32) -> Option<QueueSample> {
    let &[a, b, c, d] = values else { return None };
    if !period.is_finite() || period <= 0. || a == 0 || b < a || c < b || d < c {
        return None;
    }
    let (start, compute, graphics, overlap) = if let Some([first, x, y]) = native {
        #[cfg(test)]
        if std::env::var_os("XRACK_TEST_QUEUE_TRACE").is_some() {
            println!("clock,{a},{b},{c},{d},{first},{x},{y}");
        }
        if first == 0 || first > x || y <= x || y > c || period != 1. {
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
    let gpu_ns = ns(d - start);
    if compute == 0 || graphics == 0 || !(1..=1_000_000_000).contains(&gpu_ns) {
        return None;
    }
    Some(QueueSample {
        independent: native.is_some(),
        gpu_ns,
        compute_ns: ns(compute),
        graphics_ns: ns(graphics),
        overlap_ns: ns(overlap),
    })
}

struct Pending {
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
        Ok(sample(times, native, period))
    }
}

/// An executable split of a validated graph. The producer owns binding 0
/// (a writable array<u32>) and no input. The callback records all tasks
/// except the producer and an optional executor-owned storage draw.
pub struct OverlapArena {
    draw: Option<direct::Draw>,
    direct: bool,
    #[cfg(test)]
    bridge: bool,
    arena: Arena,
    lane: ComputeLane,
    output: Resource,
    cut: usize,
    group: wgpu::BindGroup,
    pipeline: wgpu::ComputePipeline,
    groups: [u32; 3],
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    slot: Option<super::vulkan::Slot>,
    trial: crate::specialization::QueueTrial,
    queries: Option<feedback::Queries>,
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
        graph: FrameGraph,
        parallel: Option<Plan>,
        producer: usize,
        source: &str,
        groups: [u32; 3],
        staging_limit: u64,
    ) -> Result<Self, String> {
        let plan = parallel.as_ref().unwrap_or_else(|| arena.plan());
        let (size, _words) = lane.compile(plan, producer, source, groups)?;
        let stage = plan
            .passes
            .first()
            .filter(|p| p.index == producer)
            .ok_or("producer must be the first live pass")?;
        let task = &graph.tasks[producer];
        let output = stage.barriers[0].resource;
        if task.uses.len() != 1 || task.keep || graph.resources[output.0].imported {
            return Err("expected a private one-output producer".into());
        }
        let cut = plan
            .passes
            .iter()
            .position(|p| p.dependencies.contains(&producer))
            .ok_or("producer must have a live consumer")?;
        if cut < 2 || !plan.passes[1..cut].iter().any(|p| p.pipe == Pipe::Graphics) {
            return Err("no independent graphics prefix".into());
        }
        if plan.passes[1..cut].iter().any(|p| {
            graph.tasks[p.index]
                .uses
                .iter()
                .any(|u| u.resource == output)
        }) {
            return Err("unfenced producer read".into());
        }
        arena.replace_with_copy(&graph, plan.clone(), Some(output))?;
        let d = &lane.device;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("RDG producer"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("RDG producer"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: arena.buffer(output)?.as_entire_binding(),
            }],
        });
        let timed = d.features().contains(
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
        );
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let slot = if let Some(native) = &lane.native
            && size <= staging_limit
            && parallel.is_some()
            && !_words.is_empty()
        {
            let buffer = d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("RDG producer private slot"),
                size,
                mapped_at_creation: false,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
            });
            match super::vulkan::Slot::new(
                native.clone(),
                d,
                &lane.queue,
                buffer,
                &_words,
                groups,
                timed,
            ) {
                Ok(slot) => Some(slot),
                Err(error) => {
                    tracing::warn!(%error,"using serial RDG producer");
                    None
                }
            }
        } else {
            None
        };
        let mut executor = Self {
            draw: None,
            direct: false,
            #[cfg(test)]
            bridge: false,
            arena,
            lane,
            output,
            cut,
            group,
            pipeline,
            groups,
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            slot,
            trial: crate::specialization::QueueTrial::new(),
            queries: None,
            pending: None,
            last: None,
            used: false,
            timed,
            private_bytes: 0,
        };
        if executor.independent() {
            executor.private_bytes = size.min(staging_limit);
        }
        Ok(executor)
    }
    pub fn arena(&self) -> &Arena {
        &self.arena
    }
    pub fn import_buffer(&mut self, id: Resource, b: &wgpu::Buffer) -> Result<(), String> {
        self.arena.import_buffer(id, b)
    }
    pub fn import_texture(&mut self, id: Resource, t: &wgpu::Texture) -> Result<(), String> {
        self.arena.import_texture(id, t)
    }
    pub fn independent(&self) -> bool {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        {
            self.slot.is_some()
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        {
            false
        }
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
    pub fn preferred(&self) -> QueuePolicy {
        if self.trial.winner() {
            QueuePolicy::Overlap
        } else {
            QueuePolicy::Serial
        }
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
            adaptive() && self.slot.as_ref().is_some_and(|s| s.timed)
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
            self.slot.as_ref().is_some_and(|s| s.available())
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
        let split = available
            && match policy {
                QueuePolicy::Serial => false,
                QueuePolicy::Overlap => true,
                QueuePolicy::Auto => turn.unwrap_or_else(|| self.trial.winner()),
            };
        let measure = self.timed
            && self.pending.is_none()
            && (!auto || turn.is_some())
            && (!split || self.can_compare());
        let d = &self.lane.device;
        let mut first = d.create_command_encoder(&Default::default());
        let passes = &self.arena.plan().passes;
        let queries = measure.then(|| {
            self.queries
                .get_or_insert_with(|| feedback::Queries::new(d, 2))
        });
        let stamp = |enc: &mut wgpu::CommandEncoder, i| {
            if let Some(q) = queries.as_ref() {
                enc.write_timestamp(&q.set, i)
            }
        };
        stamp(&mut first, 0);
        if !split {
            first.clear_buffer(self.arena.buffer(self.output)?, 0, None);
            let mut pass = first.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("RDG serial producer"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.dispatch_workgroups(self.groups[0], self.groups[1], self.groups[2]);
        }
        if !split {
            stamp(&mut first, 1);
        }
        self.arena
            .record(&passes[1..self.cut], &mut first, &mut record)?;
        stamp(&mut first, if split { 1 } else { 2 });
        let mut prefix = None;
        let direct = split && self.draw.is_some();
        #[cfg(test)]
        let direct = direct && !self.bridge;
        if split {
            prefix = Some(first.finish());
            first = d.create_command_encoder(&Default::default());
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            if !direct {
                self.slot
                    .as_ref()
                    .ok_or("missing native slot")?
                    .copy(&mut first, self.arena.buffer(self.output)?)?;
            }
            stamp(&mut first, 2);
        }
        let mut sealed = None;
        let mut tail = self.cut;
        if let Some(draw) = &self.draw {
            draw.record(&mut first, direct)?;
            tail += 1;
            // Never hand an encoder referencing private queue storage to a
            // user callback. A cancelled tail discards these commands too.
            if tail < passes.len() && split {
                sealed = Some(first.finish());
                first = d.create_command_encoder(&Default::default());
            }
        }
        self.arena
            .record(&passes[tail..], &mut first, &mut record)?;
        stamp(&mut first, 3);
        let primary = queries.map(|q| q.finish(&mut first));
        let last = first.finish();
        let (index, native) = if let Some(prefix) = prefix {
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            {
                let (tx, rx) = if measure {
                    let (tx, rx) = mpsc::sync_channel(1);
                    (Some(tx), Some(rx))
                } else {
                    (None, None)
                };
                let slot = self.slot.as_mut().ok_or("missing native slot")?;
                (
                    slot.submit(
                        &self.lane.queue,
                        prefix,
                        sealed.into_iter().chain([last]),
                        tx,
                    )?,
                    rx,
                )
            }
            #[cfg(not(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            )))]
            {
                let _ = prefix;
                return Err("unexpected native submission".into());
            }
        } else {
            (self.lane.queue.submit([last]), None)
        };
        if let Some(primary) = primary {
            self.pending = Some(Pending {
                auto,
                age: 0,
                primary,
                native,
                times: None,
            });
        }
        self.used = split;
        self.direct = direct;
        Ok(index)
    }
}
