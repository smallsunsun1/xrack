//! Opt-in timing of the commands of one player. No waits, global query
//! pool or device-wide VRAM estimates. A read belongs to its submitted
//! effect ticks even when the owning viewport has since moved on.
use super::{Usage, w};
use std::{collections::VecDeque, sync::mpsc};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResidentBytes {
    pub particles: u64,
    pub trails: u64,
    pub events: u64,
    pub work: u64,
    pub tables: u64,
    pub fluid: u64,
    pub meshes: u64,
    /// Logical image bytes. Driver alignment, allocation pools, transient
    /// pass uploads, external targets and pipeline internals are excluded.
    pub images: u64,
}
impl ResidentBytes {
    pub fn buffers(&self) -> u64 {
        self.particles
            + self.trails
            + self.events
            + self.work
            + self.tables
            + self.fluid
            + self.meshes
    }
    pub fn total(&self) -> u64 {
        self.buffers() + self.images
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interval {
    Simulation,
    Draw,
}
#[derive(Debug, Clone, Copy)]
pub struct DeviceSample {
    pub sequence: u64,
    pub scope: Interval,
    pub from: u64,
    pub tick: u64,
    pub nanoseconds: f64,
}
/// Complete counters since profiling was enabled or the clock rewound.
/// The ring of individual intervals is bounded independently.
#[derive(Debug, Default, Clone, Copy)]
pub struct IntervalStats {
    pub count: u64,
    pub total_ns: f64,
    pub min_ns: Option<f64>,
    pub max_ns: Option<f64>,
    pub latest: Option<DeviceSample>,
}
impl IntervalStats {
    fn add(&mut self, s: DeviceSample) {
        self.count += 1;
        self.total_ns += s.nanoseconds;
        self.min_ns = Some(self.min_ns.map_or(s.nanoseconds, |n| n.min(s.nanoseconds)));
        self.max_ns = Some(self.max_ns.map_or(s.nanoseconds, |n| n.max(s.nanoseconds)));
        if self.latest.is_none_or(|v| s.sequence > v.sequence) {
            self.latest = Some(s);
        }
    }
    pub fn mean_ns(&self) -> Option<f64> {
        (self.count > 0).then(|| self.total_ns / self.count as f64)
    }
}
const HISTORY: usize = 128;
const MAX_PENDING: usize = 32;
#[derive(Debug, Default, Clone)]
pub struct DeviceProfile {
    pub backend: Option<super::Backend>,
    pub requested: u64,
    pub simulated: u64,
    pub bytes: ResidentBytes,
    pub supported: bool,
    pub enabled: bool,
    pub skipped: u64,
    pub pending: usize,
    pub samples: Vec<DeviceSample>,
    pub simulation: IntervalStats,
    pub draw: IntervalStats,
}
impl DeviceProfile {
    pub fn stats(&self, scope: Interval) -> &IntervalStats {
        match scope {
            Interval::Simulation => &self.simulation,
            Interval::Draw => &self.draw,
        }
    }
    pub fn latest(&self, scope: Interval) -> Option<&DeviceSample> {
        self.stats(scope).latest.as_ref()
    }
    pub fn average_ns(&self, scope: Interval) -> Option<f64> {
        self.stats(scope).mean_ns()
    }
}
struct Pair {
    queries: w::QuerySet,
    resolve: w::Buffer,
    read: w::Buffer,
}
impl Pair {
    fn new(device: &w::Device) -> Self {
        let allocate = |usage| {
            device.create_buffer(&w::BufferDescriptor {
                size: 16,
                usage,
                mapped_at_creation: false,
                label: Some("Effect timestamp pair"),
            })
        };
        Self {
            queries: device.create_query_set(&w::QuerySetDescriptor {
                label: Some("Effect command interval"),
                ty: w::QueryType::Timestamp,
                count: 2,
            }),
            resolve: allocate(Usage::QUERY_RESOLVE | Usage::COPY_SRC),
            read: allocate(Usage::MAP_READ | Usage::COPY_DST),
        }
    }
    fn elapsed(&self, period: f32) -> Option<f64> {
        let bytes = self.read.slice(..).get_mapped_range().ok()?;
        let lo = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
        let hi = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let ns = hi.checked_sub(lo)? as f64 * f64::from(period);
        (ns.is_finite() && period > 0.).then_some(ns)
    }
}
pub(super) struct Recording {
    pair: Pair,
    scope: Interval,
    start: u64,
}
struct Waiting {
    sequence: u64,
    job: Recording,
    stop: u64,
    mapped: mpsc::Receiver<Result<(), w::BufferAsyncError>>,
    period: f32,
}
#[derive(Default)]
pub(super) struct Meter {
    pub enabled: bool,
    device: Option<w::Device>,
    supported: bool,
    history: VecDeque<DeviceSample>,
    simulation: IntervalStats,
    draw: IntervalStats,
    skipped: u64,
    pending: VecDeque<Waiting>,
    available: Vec<Pair>,
    sequence: u64,
}
impl Meter {
    pub fn clear(&mut self) {
        *self = Self {
            enabled: self.enabled,
            ..Default::default()
        };
    }
    pub fn collect(&mut self) {
        let mut outstanding = VecDeque::new();
        while let Some(item) = self.pending.pop_front() {
            match item.mapped.try_recv() {
                Ok(Ok(())) => {
                    let duration = item.job.pair.elapsed(item.period);
                    item.job.pair.read.unmap();
                    if let Some(nanoseconds) = duration {
                        let sample = DeviceSample {
                            sequence: item.sequence,
                            scope: item.job.scope,
                            from: item.job.start,
                            tick: item.stop,
                            nanoseconds,
                        };
                        match sample.scope {
                            Interval::Simulation => self.simulation.add(sample),
                            Interval::Draw => self.draw.add(sample),
                        }
                        let position = self
                            .history
                            .partition_point(|s| s.sequence < sample.sequence);
                        self.history.insert(position, sample);
                        if self.history.len() > HISTORY {
                            self.history.pop_front();
                        }
                    } else {
                        self.skipped += 1;
                    }
                    self.available.push(item.job.pair);
                }
                Err(mpsc::TryRecvError::Empty) => outstanding.push_back(item),
                _ => self.skipped += 1,
            }
        }
        self.pending = outstanding;
    }
    pub fn begin(
        &mut self,
        d: &w::Device,
        e: &mut w::CommandEncoder,
        scope: Interval,
        tick: u64,
    ) -> Option<Recording> {
        if !self.enabled {
            return None;
        }
        if self.device.as_ref() != Some(d) {
            self.clear();
            self.device = Some(d.clone());
            self.supported = d.features().contains(
                w::Features::TIMESTAMP_QUERY | w::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
            );
        }
        if !self.supported {
            return None;
        }
        self.collect();
        if self.pending.len() >= MAX_PENDING {
            self.skipped += 1;
            return None;
        }
        let pair = self.available.pop().unwrap_or_else(|| Pair::new(d));
        e.write_timestamp(&pair.queries, 0);
        Some(Recording {
            pair,
            scope,
            start: tick,
        })
    }
    pub fn end(
        &mut self,
        job: Option<Recording>,
        queue: &w::Queue,
        e: &mut w::CommandEncoder,
        tick: u64,
    ) {
        let Some(job) = job else { return };
        e.write_timestamp(&job.pair.queries, 1);
        e.resolve_query_set(&job.pair.queries, 0..2, &job.pair.resolve, 0);
        e.copy_buffer_to_buffer(&job.pair.resolve, 0, &job.pair.read, 0, 16);
        let (sender, mapped) = mpsc::sync_channel(1);
        e.map_buffer_on_submit(&job.pair.read, w::MapMode::Read, .., move |value| {
            let _ = sender.send(value);
        });
        self.sequence += 1;
        self.pending.push_back(Waiting {
            job,
            stop: tick,
            sequence: self.sequence,
            period: queue.get_timestamp_period(),
            mapped,
        });
    }
    pub fn report(&mut self) -> DeviceProfile {
        self.collect();
        let samples = self.history.iter().copied().collect::<Vec<_>>();
        DeviceProfile {
            enabled: self.enabled,
            supported: self.supported,
            samples,
            skipped: self.skipped,
            pending: self.pending.len(),
            simulation: self.simulation,
            draw: self.draw,
            ..Default::default()
        }
    }
}
impl super::GpuSystem {
    pub fn resident_bytes(&self) -> ResidentBytes {
        ResidentBytes {
            particles: self.particles.size(),
            trails: self.trails.size(),
            events: self.events.size() + self.empty.size(),
            work: self.requests.size() + self.scratch.size(),
            tables: self.config.size() + self.tables.size(),
            fluid: self.flow.as_ref().map_or(0, |f| f.resident_bytes()),
            ..Default::default()
        }
    }
}
