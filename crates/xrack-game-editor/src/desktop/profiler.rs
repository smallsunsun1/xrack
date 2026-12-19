//! Fixed-step CPU work and asynchronous viewport statistics are independent
//! series. A missing or partial GPU timestamp is never a zero-duration frame.
use super::{Editor, Studio, invalid};
use crate::studio_ui::SampleBar;
use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write as _,
    fs,
    io::{self, Write},
    path::Path,
    time::Duration,
};
use xrack::engine::FrameSample;
use xrack_runtime::RenderStats3D;

const KEEP: usize = 120;
#[derive(Default)]
pub(super) struct Capture {
    cpu: VecDeque<FrameSample>,
    view: VecDeque<RenderStats3D>,
    selected: Option<u64>,
    frozen: bool,
    budget: u32,
    after: Option<u64>,
    cleared_view: Option<i64>,
    export: String,
}
fn work(s: &FrameSample) -> Duration {
    s.simulation + s.extraction
}
fn ms(t: Duration) -> f64 {
    t.as_secs_f64() * 1000.
}
fn summary(mut data: Vec<f64>, limit: f64) -> String {
    if data.is_empty() {
        return "No valid samples".into();
    }
    data.sort_by(f64::total_cmp);
    let n = data.len();
    let pct = |p: usize| data[(p * n).div_ceil(100) - 1];
    let late = data.iter().filter(|v| **v > limit).count();
    format!(
        "{n} Samples    P50 {:.2}    P95 {:.2}    P99 {:.2}    Peak {:.2} ms    Over budget {late}",
        pct(50),
        pct(95),
        pct(99),
        pct(100)
    )
}
impl Capture {
    pub(super) fn collect(
        &mut self,
        ui: &mut Studio,
        latest: Option<&FrameSample>,
        view: Option<&RenderStats3D>,
    ) {
        if !self.frozen {
            if let Some(s) = latest
                && self.after.is_none_or(|f| s.frame > f)
                && self.cpu.back().is_none_or(|f| f.frame != s.frame)
            {
                if self.cpu.len() == KEEP {
                    self.cpu.pop_front();
                }
                self.cpu.push_back(s.clone());
            }
            if let Some(v) = view.filter(|v| v.valid && Some(v.frame) != self.cleared_view) {
                self.cleared_view = None;
                if let Some(saved) = self.view.iter_mut().find(|s| s.frame == v.frame) {
                    if !saved.gpu_valid || saved.gpu_truncated || (v.gpu_valid && !v.gpu_truncated)
                    {
                        *saved = v.clone();
                    }
                } else {
                    if self.view.len() == KEEP {
                        self.view.pop_front();
                    }
                    self.view.push_back(v.clone());
                }
            }
        }
        if !ui.get_profile_open() {
            return;
        }
        let fps = if self.budget == 0 { 60 } else { self.budget };
        let limit = 1000. / f64::from(fps);
        let values = self.cpu.iter().map(|s| ms(work(s))).collect::<Vec<_>>();
        let ceiling = values
            .iter()
            .copied()
            .fold(limit * 0.1, f64::max)
            .max(0.001);
        let selected = self.cpu.iter().find(|s| Some(s.frame) == self.selected);
        if selected.is_none() {
            self.selected = None;
        }
        let selected = selected.or_else(|| self.cpu.back());
        let mut systems = BTreeMap::<&str, (f64, f64, usize)>::new();
        let mut bars = Vec::new();
        for (i, s) in self.cpu.iter().enumerate() {
            for timing in s.systems.iter().filter(|s| !s.skipped) {
                let v = ms(timing.elapsed);
                let item = systems.entry(timing.name).or_default();
                item.0 += v;
                item.1 = item.1.max(v);
                item.2 += 1;
            }
            bars.push(SampleBar {
                slot: i as i64,
                frame: s.frame as i64,
                sim: ms(s.simulation) / ceiling,
                extract: ms(s.extraction) / ceiling,
                late: ms(work(s)) > limit,
                selected: selected.is_some_and(|f| f.frame == s.frame),
            });
        }
        let mut aggregate = systems.into_iter().collect::<Vec<_>>();
        aggregate.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
        let mut rows = String::new();
        for (name, (total, peak, n)) in aggregate.into_iter().take(7) {
            let _ = writeln!(
                rows,
                "{name:<24}  {:>8.1}  {:>8.1}  {n:>4}",
                1000. * total / n as f64,
                1000. * peak
            );
        }
        let mut detail = String::new();
        if let Some(s) = selected {
            let mut timings = s.systems.iter().filter(|r| !r.skipped).collect::<Vec<_>>();
            timings.sort_by_key(|v| std::cmp::Reverse(v.elapsed));
            for t in timings.into_iter().take(7) {
                let _ = writeln!(
                    detail,
                    "{:<25} {:>8.1} µs  {:>5} rows",
                    t.name,
                    1000. * ms(t.elapsed),
                    t.rows
                        .map_or_else(|| "—".to_string(), |rows| rows.to_string())
                );
            }
        }
        let gpu = self
            .view
            .iter()
            .filter(|v| v.gpu_valid && !v.gpu_truncated)
            .map(|v| v.gpu_nanos as f64 / 1e6)
            .collect();
        let intervals = self
            .view
            .iter()
            .filter(|v| v.presentation_timing_valid && !v.presentation_timing_truncated)
            .map(|v| (v.presentation_frame, v.presentation_interval_micros))
            .collect::<BTreeMap<_, _>>();
        let presented = intervals.values().map(|&n| n as f64 * 0.001).collect();
        ui.set_profile_bars(bars);
        ui.set_profile_cpu(summary(values, limit));
        ui.set_profile_gpu(summary(gpu, limit));
        ui.set_profile_present(summary(presented, limit));
        ui.set_profile_scale(format!(
            "Y axis {:.2} ms  ·  Budget {:.2} ms",
            ceiling, limit
        ));
        ui.set_profile_focus(selected.map_or_else(
            || "Play to capture fixed-step data".into(),
            |s| {
                format!(
                    "F{}  ·  Simulation {:.3} ms     Extract {:.3} ms     Entities {}     Traffic {} / {} B",
                    s.frame,
                    ms(s.simulation),
                    ms(s.extraction),
                    s.entities,
                    s.network.read_bytes,
                    s.network.written_bytes
                )
            },
        ));
        ui.set_profile_view(self.view.back().map_or_else(
            || "Wait 3D Viewport feedback".into(),
            |v| {
                format!(
                    "{}    Viewport F{}    {} × {}    Paint {}    Particles {}    Cache {:.1} MiB",
                    v.graphics_backend,
                    v.frame,
                    v.raster_width,
                    v.raster_height,
                    v.draw_calls,
                    v.particle_submitted,
                    (v.cached_texture_bytes + v.cached_mesh_bytes) as f64 / 1048576.
                )
            },
        ));
        ui.set_profile_total(rows);
        ui.set_profile_detail(detail);
        ui.set_profile_frozen(self.frozen);
        ui.set_profile_fps(fps.into());
        ui.set_profile_path(self.export.clone());
    }
    fn save(&self, file: &Path) -> io::Result<String> {
        if self.cpu.is_empty() && self.view.is_empty() {
            return Err(invalid("Capture a frame first"));
        }
        let dir = tempfile::Builder::new()
            .prefix("xrack-profile-")
            .tempdir_in(
                file.parent()
                    .ok_or_else(|| invalid("Cannot find project folder"))?,
            )?;
        let mut frames = fs::File::create_new(dir.path().join("frames.csv"))?;
        let mut systems = fs::File::create_new(dir.path().join("systems.csv"))?;
        let mut viewport = fs::File::create_new(dir.path().join("viewport.csv"))?;
        FrameSample::csv_header(&mut frames)?;
        writeln!(systems, "frame,tick,system,cpu_ns,rows,commands,skipped")?;
        for sample in &self.cpu {
            sample.write_csv(&mut frames)?;
            for t in &sample.systems {
                writeln!(
                    systems,
                    "{},{},\"{}\",{},{},{},{}",
                    sample.frame,
                    sample.time.tick,
                    t.name.replace('"', "\"\""),
                    t.elapsed.as_nanos(),
                    t.rows.map(|n| n.to_string()).unwrap_or_default(),
                    t.commands,
                    t.skipped
                )?;
            }
        }
        writeln!(
            viewport,
            "viewport_frame,revision,cpu_us,gpu_ns,draws,particles,mesh_bytes,texture_bytes,presentation_frame,present_interval_us"
        )?;
        for v in &self.view {
            let gpu = if v.gpu_valid && !v.gpu_truncated {
                v.gpu_nanos.to_string()
            } else {
                String::new()
            };
            let timing = if v.presentation_timing_valid && !v.presentation_timing_truncated {
                format!(
                    "{},{}",
                    v.presentation_frame, v.presentation_interval_micros
                )
            } else {
                ",".into()
            };
            writeln!(
                viewport,
                "{},{},{},{},{},{},{},{},{}",
                v.frame,
                v.revision,
                v.cpu_micros,
                gpu,
                v.draw_calls,
                v.particle_submitted,
                v.cached_mesh_bytes,
                v.cached_texture_bytes,
                timing
            )?;
        }
        frames.sync_all()?;
        systems.sync_all()?;
        viewport.sync_all()?;
        Ok(dir.keep().to_string_lossy().into_owned())
    }
}
impl Editor {
    pub(super) fn profile_action(&mut self, action: &str, value: i64) -> io::Result<&'static str> {
        let trace = &mut self.panels.capture;
        match action {
            "profile-freeze" => trace.frozen = !trace.frozen,
            "profile-fps" if matches!(value, 30 | 60 | 120) => trace.budget = value as u32,
            "profile-clear" => {
                trace.after = self
                    .session
                    .as_ref()
                    .and_then(|s| s.sample.as_ref())
                    .map(|s| s.frame);
                trace.cleared_view = self
                    .panels
                    .last_view
                    .as_ref()
                    .map(|v| v.frame)
                    .or(trace.cleared_view);
                trace.view.clear();
                trace.cpu.clear();
                trace.selected = None;
                trace.export.clear();
                self.panels.last_view = None;
            }
            "profile-peak" => {
                trace.selected = trace.cpu.iter().max_by_key(|s| work(s)).map(|s| s.frame)
            }
            "profile-follow" => trace.selected = None,
            "profile-select" if trace.cpu.iter().any(|s| s.frame == value as u64) => {
                trace.selected = Some(value as u64)
            }
            "profile-export" => {
                trace.export = trace.save(self.file.path())?;
                return Ok("Exported CPU, System and viewport samples");
            }
            _ => return Err(invalid("Invalid profiler action")),
        }
        Ok("Profiler updated")
    }
}
