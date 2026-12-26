use super::*;
use crate::{
    ecs::SystemTiming,
    renderer::{
        SceneDrawStats, TransientUsage,
        gpu_world::{DeviceUsage, Statistics, TextureUsage},
    },
    runtime::ViewportStatistics,
};
use std::io::{self, Write};

#[derive(Clone, Debug, Default)]
pub struct StreamMetrics {
    pub catalog: usize,
    pub active: usize,
    pub cells: usize,
    pub waiting: usize,
    pub loaded: usize,
    pub released: usize,
    pub woke: usize,
    pub slept: usize,
    pub blocked: usize,
    pub failed: usize,
}
impl StreamMetrics {
    pub(super) fn merge(&mut self, m: Self) {
        self.catalog = m.catalog;
        self.active = m.active;
        self.cells = m.cells;
        self.waiting = m.waiting;
        self.loaded += m.loaded;
        self.released += m.released;
        self.woke += m.woke;
        self.slept += m.slept;
        self.blocked += m.blocked;
        self.failed += m.failed;
    }
}
#[derive(Debug, Clone)]
pub struct GraphicsSample {
    pub draws: SceneDrawStats,
    pub textures: TextureUsage,
    pub device_memory: DeviceUsage,
    pub transient: TransientUsage,
    pub viewports: Option<ViewportStatistics>,
    pub batches: Vec<(u32, usize, Statistics)>,
}
#[derive(Debug, Clone)]
pub struct FrameSample {
    pub started: Instant,
    pub ecs: Option<crate::ecs::WorldUsage>,
    pub frame: u64,
    pub time: FixedTime,
    pub step: Advance,
    pub simulation: Duration,
    pub stream_time: Duration,
    pub extraction: Duration,
    pub entities: usize,
    pub render: Extraction,
    pub memory: WorldReservation,
    pub cache: AssetUsage,
    pub streaming: StreamMetrics,
    pub systems: Vec<SystemTiming>,
    pub network: Traffic,
    pub submit: Option<Duration>,
    pub graphics: Option<GraphicsSample>,
}
impl FrameSample {
    /// Sample after rendering. Timestamps are asynchronous and retain their
    /// actual frame number. Never treat an unavailable query as zero time.
    pub fn capture_graphics(&mut self, renderer: &mut Renderer, world: &RenderWorld) {
        renderer.poll_viewport_gpu_timing();
        self.graphics = Some(GraphicsSample {
            draws: renderer.scene_draw_stats(),
            textures: renderer.world_texture_usage(),
            device_memory: renderer.world_memory_usage(),
            transient: renderer.transient_usage(),
            viewports: renderer.viewport_statistics().cloned(),
            batches: world.statistics(),
        });
    }
    pub fn csv_header(out: &mut impl Write) -> io::Result<()> {
        writeln!(
            out,
            "frame,tick,steps,dropped_us,simulation_us,stream_us,extract_us,entities,visible,batches,updated,catalog,cells,waiting,blocked,failures,cpu_bytes,gpu_reserved_bytes,atlas_bytes,actor_upload_bytes,read_bytes,written_bytes,gpu_frame,gpu_ns,submit_us,transient_limit,transient_cached,transient_in_flight,transient_uncached,transient_peak,resource_frame,device_allocated,device_reserved,world_reservation,world_peak,world_refusals,gi_scratch,gi_scratch_saved,shared_light_frames,meshlet_vertices,unbinned_vertices,resident_views_total,resident_runs_total,resident_rows_total,resident_selected_total,resident_inactive_total,resident_shared_total,resident_seeds_total,resident_evictions_total,resident_slots,resident_cpu_row_bytes,resident_gpu_row_bytes"
        )
    }
    pub fn write_csv(&self, out: &mut impl Write) -> io::Result<()> {
        let gpu = self
            .graphics
            .as_ref()
            .and_then(|g| g.viewports.as_ref()?.gpu.as_ref())
            .filter(|g| !g.truncated);
        let stream = &self.streaming;
        let optional = |v: Option<u64>| v.map(|n| n.to_string()).unwrap_or_default();
        write!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            self.frame,
            self.time.tick,
            self.step.steps,
            self.step.dropped.as_micros(),
            self.simulation.as_micros(),
            self.stream_time.as_micros(),
            self.extraction.as_micros(),
            self.entities,
            self.render.visible,
            self.render.batches,
            self.render.updated,
            stream.catalog,
            stream.cells,
            stream.waiting,
            stream.blocked,
            stream.failed,
            self.memory.source_bytes
                + (self.cache.resident_bytes + self.cache.loading_bytes) as u64,
            self.memory.buffer_bytes + self.memory.atlas_bytes,
            optional(self.graphics.as_ref().map(|g| g.textures.resident_bytes)),
            optional(
                self.graphics.as_ref().map(|g| g
                    .batches
                    .iter()
                    .map(|(_, _, s)| s.actor_bytes)
                    .sum())
            ),
            self.network.read_bytes,
            self.network.written_bytes,
            optional(gpu.map(|g| g.frame)),
            optional(gpu.map(|g| g.views.iter().map(|v| v.gpu_nanos).sum()))
        )?;
        let transient = self.graphics.as_ref().map(|g| g.transient);
        let resources = self
            .graphics
            .as_ref()
            .and_then(|g| g.viewports.as_ref()?.resources);
        let device = resources.and_then(|r| r.allocator);
        let allocation = self.graphics.as_ref().map(|g| g.device_memory);
        let sum = |field: fn(&Statistics) -> u64| {
            optional(
                self.graphics
                    .as_ref()
                    .map(|g| g.batches.iter().map(|(_, _, stats)| field(stats)).sum()),
            )
        };
        write!(
            out,
            ",{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            self.submit
                .map(|v| v.as_micros().to_string())
                .unwrap_or_default(),
            optional(transient.map(|t| t.cache_limit)),
            optional(transient.map(|t| t.cached_bytes)),
            optional(transient.map(|t| t.in_flight_bytes)),
            optional(transient.map(|t| t.uncached_bytes)),
            optional(transient.map(|t| t.peak_bytes)),
            optional(resources.map(|r| r.frame)),
            optional(device.map(|d| d.allocated_bytes)),
            optional(device.map(|d| d.reserved_bytes)),
            optional(allocation.map(|v| v.reserved_bytes)),
            optional(allocation.map(|v| v.peak_bytes)),
            optional(allocation.map(|v| v.rejected)),
            optional(allocation.map(|v| v.scratch_bytes)),
            optional(allocation.map(|v| v.scratch_saved_bytes)),
            sum(|s| s.shared_light_frames),
            sum(|s| u64::from(s.meshlet_vertex_slots)),
            sum(|s| u64::from(s.meshlet_unbinned_slots))
        )?;
        if let Some(graphics) = &self.graphics {
            let d = &graphics.draws;
            writeln!(
                out,
                ",{},{},{},{},{},{},{},{},{},{},{}",
                d.resident_table_views,
                d.resident_table_runs,
                d.resident_table_rows,
                d.resident_selected_views,
                d.resident_inactive_rows,
                d.resident_shared_views,
                d.resident_table_seeds,
                d.resident_table_evictions,
                d.resident_table_slots,
                d.resident_table_cpu_bytes,
                d.resident_table_gpu_bytes
            )
        } else {
            writeln!(out, ",,,,,,,,,,,")
        }
    }
}

/// Bounded owner-thread samples. Repeated GPU frame IDs are retained in
/// the raw samples but exported only once in the GPU pass table.
pub struct FrameHistory {
    capacity: usize,
    samples: std::collections::VecDeque<FrameSample>,
}
impl Default for FrameHistory {
    fn default() -> Self {
        Self {
            capacity: 120,
            samples: Default::default(),
        }
    }
}
impl FrameHistory {
    pub fn set_capacity(&mut self, frames: usize) {
        self.capacity = frames;
        self.samples
            .drain(..self.samples.len().saturating_sub(frames));
    }
    pub fn clear(&mut self) {
        self.samples.clear();
    }
    pub fn samples(&self) -> impl ExactSizeIterator<Item = &FrameSample> + DoubleEndedIterator {
        self.samples.iter()
    }
    pub(super) fn push(&mut self, sample: &FrameSample) {
        if self.capacity == 0 {
            return;
        }
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(sample.clone());
    }
    pub fn slowest_cpu(&self) -> Option<&FrameSample> {
        self.samples
            .iter()
            .max_by_key(|s| s.simulation + s.extraction)
    }
    /// Three tables use frame numbers as join keys. Submission time can
    /// include readback when the caller's submission closure takes a snapshot.
    pub fn export(
        &self,
        mut frames: impl Write,
        mut ecs: impl Write,
        mut gpu: impl Write,
    ) -> io::Result<()> {
        FrameSample::csv_header(&mut frames)?;
        writeln!(
            ecs,
            "frame,tick,system,stage,wave,batch,rows,commands,skipped,cpu_ns,row_batches"
        )?;
        writeln!(
            gpu,
            "first_observed_on,gpu_frame,viewport,pass,count,gpu_ns"
        )?;
        let mut seen = std::collections::BTreeSet::new();
        let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        for s in &self.samples {
            s.write_csv(&mut frames)?;
            for row in &s.systems {
                writeln!(
                    ecs,
                    "{},{},{},{:?},{},{},{},{},{},{},{}",
                    s.frame,
                    s.time.tick,
                    quote(row.name),
                    row.stage,
                    row.wave,
                    row.batch,
                    row.rows.map(|n| n.to_string()).unwrap_or_default(),
                    row.commands,
                    row.skipped,
                    row.elapsed.as_nanos(),
                    row.row_batches
                )?;
            }
            if let Some(timing) = s
                .graphics
                .as_ref()
                .and_then(|g| g.viewports.as_ref()?.gpu.as_ref())
                && !timing.truncated
                && seen.insert(timing.frame)
            {
                for view in &timing.views {
                    let name = view
                        .id
                        .clone()
                        .unwrap_or_else(|| format!("{:?}", view.path));
                    for pass in &view.passes {
                        writeln!(
                            gpu,
                            "{},{},{},{},{},{}",
                            s.frame,
                            timing.frame,
                            quote(&name),
                            quote(&pass.name),
                            pass.count,
                            pass.gpu_nanos
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Hysteresis over completed GPU samples. Hosts choose how much of their
/// frame interval is available to the viewport. A lower scale selects
/// cheaper authored LODs without affecting the frustum or output size.
#[derive(Clone, Debug)]
pub struct LodBudget {
    target: Duration,
    floor: f32,
    scale: f32,
    last: Option<u64>,
    slow: u8,
    fast: u8,
}
impl LodBudget {
    pub fn new(target: Duration, floor: f32) -> Result<Self, String> {
        if target.is_zero() || !(0.125..=1.).contains(&floor) {
            return Err("invalid LOD time budget or minimum scale".into());
        }
        Ok(Self {
            target,
            floor,
            scale: 1.,
            last: None,
            slow: 0,
            fast: 0,
        })
    }
    /// Use an independent controller per source when changing resolution.
    /// Only complete, newer GPU timings can alter the producer's extent.
    pub fn adjust_resolution(
        &mut self,
        view: &mut crate::renderer::gpu_world::resolve::View,
        frame: u64,
        elapsed: Duration,
    ) -> Result<Option<[u32; 2]>, String> {
        self.observe(frame, elapsed)
            .map(|scale| view.set_scale(scale))
            .transpose()
    }
    pub fn scale(&self) -> f32 {
        self.scale
    }
    pub fn observe(&mut self, frame: u64, elapsed: Duration) -> Option<f32> {
        if elapsed.is_zero() || self.last.is_some_and(|last| frame <= last) {
            return None;
        }
        self.last = Some(frame);
        let previous = self.scale;
        if elapsed > self.target {
            self.fast = 0;
            self.slow += 1;
            if self.slow == 3 {
                self.slow = 0;
                self.scale = (self.scale * 0.8).max(self.floor);
            }
        } else if elapsed.as_secs_f64() < self.target.as_secs_f64() * 0.65 {
            self.slow = 0;
            self.fast += 1;
            if self.fast == 90 {
                self.fast = 0;
                self.scale = (self.scale * 1.1).min(1.);
            }
        } else {
            self.slow = 0;
            self.fast = 0;
        }
        (self.scale != previous).then_some(self.scale)
    }
}

/// Summaries are computed over the retained history only. Delayed and
/// duplicate GPU observations are deduplicated by their actual frame ID.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FrameAudit {
    pub frames: usize,
    pub timed_gpu_frames: usize,
    pub cpu_p95: Option<Duration>,
    pub gpu_p95: Option<Duration>,
    pub peak_reserved: u64,
    pub peak_shared_geometry: u64,
    pub peak_geometry_saved: u64,
    pub dropped: Duration,
    pub stream_errors: usize,
}
impl FrameHistory {
    pub fn audit(&self) -> FrameAudit {
        fn percentile(mut v: Vec<Duration>) -> Option<Duration> {
            v.sort_unstable();
            v.get(v.len().saturating_mul(95).div_ceil(100).checked_sub(1)?)
                .copied()
        }
        let mut result = FrameAudit::default();
        let mut cpu = vec![];
        let mut gpu = BTreeMap::new();
        for sample in &self.samples {
            cpu.push(sample.simulation + sample.extraction);
            result.stream_errors = result.stream_errors.saturating_add(sample.streaming.failed);
            result.dropped = result.dropped.saturating_add(sample.step.dropped);
            if let Some(g) = &sample.graphics {
                let m = g.device_memory;
                result.peak_reserved = result.peak_reserved.max(m.reserved_bytes);
                result.peak_shared_geometry = result.peak_shared_geometry.max(m.geometry_bytes);
                result.peak_geometry_saved = result.peak_geometry_saved.max(m.geometry_saved_bytes);
                if let Some(t) = g.viewports.as_ref().and_then(|v| v.gpu.as_ref())
                    && !t.truncated
                    && !t.views.is_empty()
                {
                    let ns = t
                        .views
                        .iter()
                        .fold(0u64, |total, v| total.saturating_add(v.gpu_nanos));
                    gpu.insert(t.frame, Duration::from_nanos(ns));
                }
            }
        }
        result.frames = cpu.len();
        result.timed_gpu_frames = gpu.len();
        result.cpu_p95 = percentile(cpu);
        result.gpu_p95 = percentile(gpu.into_values().collect());
        result
    }
    /// Cumulative counters are exported per batch. A batch that has been
    /// released and later recreated begins a new series.
    pub fn export_asset_frames(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(
            out,
            "frame,tick,asset,batch,draws,visible,pose_samples,actor_bytes,atlas_bytes,page_misses,hiz_rejected,meshlets_tested"
        )?;
        for sample in &self.samples {
            if let Some(graphics) = &sample.graphics {
                for (key, shard, s) in &graphics.batches {
                    writeln!(
                        out,
                        "{},{},{},{},{},{},{},{},{},{},{},{}",
                        sample.frame,
                        sample.time.tick,
                        key,
                        shard,
                        s.draws,
                        s.visible,
                        s.sampled_poses,
                        s.actor_bytes,
                        s.atlas_bytes,
                        s.missing_pages,
                        s.rejected_hiz,
                        s.tested_meshlets
                    )?;
                }
            }
        }
        Ok(())
    }
}
