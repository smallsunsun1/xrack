//! Four independent particle fields. Run with --benchmark for matched
//! serial/parallel simulation and synchronized GPU readback.
use clap::Parser;
use std::{
    cell::RefCell,
    f64::consts::TAU,
    num::NonZeroUsize,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
use world_views_ui::WorldMonitor;
use xrack::{
    Component, Quaternion3D, Transform3D, Value,
    ecs::{ComputeBudget, System},
    engine::{Model, RenderStyle, RenderWorld, SceneBudget, WorldViews},
    game::{FixedTime, GameApp, WorldId, WorldSet},
    layout::Interaction,
    renderer::{
        Renderer, Snapshot,
        gpu_world::{Batch, GpuWorld, Joint, Skin, Vertex, VirtualTexture, Volume},
    },
    scene3d::{Point3D, Vector3D},
};

use xrack::renderer::gpu_world::{MotionWave, ResidentMotion};
const DT: Duration = Duration::from_millis(20);
const RATES: [u16; 4] = [100, 150, 75, 50];
const MIB: u64 = 1 << 20;
const LIMITS: [u64; 4] = [16, 24, 20, 16];

#[derive(Parser)]
struct Args {
    #[arg(long)]
    benchmark: bool,
    /// Animate decorative instances from immutable GPU motion tracks.
    /// In benchmark mode compare against the parallel CPU simulation.
    #[arg(long)]
    resident: bool,
    #[arg(long)]
    snapshot: Option<PathBuf>,
    #[arg(long, requires = "benchmark")]
    csv: Option<PathBuf>,
    #[arg(long,default_value_t=4096,value_parser=clap::value_parser!(u32).range(64..=16384))]
    actors: u32,
    #[arg(long, default_value = "4")]
    workers: NonZeroUsize,
    #[arg(long,default_value_t=120,value_parser=clap::value_parser!(u32).range(8..=10000))]
    frames: u32,
    /// Close the live window after this many updates.
    #[arg(long)]
    close_after: Option<u32>,
}

fn random(i: usize, seed: usize) -> f64 {
    let mut n = (i as u32)
        .wrapping_mul(0x9e3779b9)
        .wrapping_add((seed as u32).wrapping_mul(0x45d9f3b));
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
    f64::from(n ^ (n >> 16)) / f64::from(u32::MAX)
}
fn particle(kind: usize, i: usize, n: usize, t: f64) -> Transform3D {
    let a = i as f64 / n as f64;
    let u = random(i, 1);
    let v = random(i, 2);
    let q = random(i, 3);
    let x = (a - 0.5) * 9.6;
    let [x, y, z] = match kind {
        0 => {
            let z = (u - 0.5) * 4.;
            [
                x,
                0.63 * (x * 1.14 + z * 1.3 + t).sin()
                    + 0.31 * (x * 2.3 - z * 1.2 - t).cos()
                    + 0.2 * z
                    + (v - 0.5) * 0.11,
                z * 0.48,
            ]
        }
        1 => {
            let r = 3.65 * a.sqrt();
            let p = 2.1 * r + (i % 4) as f64 * TAU / 4. + (u - 0.5) * 0.62 + t * 0.65;
            let (s, c) = p.sin_cos();
            [
                r * c,
                0.38 * r * s + 0.10 * r * c + (v - 0.5) * 0.19,
                r * s * 0.52,
            ]
        }
        2 => {
            let theta = x * 1.15 + TAU * (i % 3) as f64 / 3. + t;
            let y = theta.sin() * (0.95 + 0.43 * u) + (v - 0.5) * 0.16;
            [
                x,
                y + 0.35 * (x * 0.92 + t * 1.7).sin(),
                theta.cos() * (0.88 + 0.48 * u),
            ]
        }
        _ => {
            let theta = x * 1.95 + t * 1.5 + (i % 2) as f64 * TAU / 2.;
            let radial = if i.is_multiple_of(4) {
                u
            } else {
                0.9 + u * 0.22
            };
            [
                x,
                1.36 * radial * theta.sin() + (q - 0.5) * 0.10,
                radial * theta.cos(),
            ]
        }
    };
    let size = 0.012 + 0.023 * q * q;
    Transform3D::from_trs(
        Point3D::new(x, y, z),
        Quaternion3D::IDENTITY,
        Vector3D::new(size, size, size),
    )
}
fn style(k: usize, i: usize) -> RenderStyle {
    let palette = [
        [0.04, 0.75, 0.99],
        [1., 0.33, 0.045],
        [0.53, 0.16, 1.],
        [0.04, 0.95, 0.46],
    ];
    let glow = random(i, 3) as f32;
    let tint = palette[k].map(|v| v * (0.27 + glow * 0.87) + 0.4 * glow.powi(7));
    RenderStyle {
        tint,
        radius: 1.5,
        ..Default::default()
    }
}
fn resident_particle(kind: usize, i: usize, n: usize) -> (Transform3D, ResidentMotion) {
    let a = i as f64 / n as f64;
    let (u, v, q) = (random(i, 1), random(i, 2), random(i, 3));
    let x = (a - 0.5) * 9.6;
    let wave = |s: [f64; 3], c: [f64; 3], phase: f64, speed: f32| MotionWave {
        sine: s.map(|n| n as f32),
        cosine: c.map(|n| n as f32),
        phase: phase as f32,
        speed,
    };
    let none = MotionWave::default();
    let zero = [0.; 3];
    let (pos, waves) = match kind {
        0 => {
            let z = (u - 0.5) * 4.;
            (
                [x, 0.2 * z + (v - 0.5) * 0.11, z * 0.48],
                [
                    wave([0., 0.63, 0.], zero, x * 1.14 + z * 1.3, 1.),
                    wave(zero, [0., 0.31, 0.], x * 2.3 - z * 1.2, -1.),
                ],
            )
        }
        1 => {
            let r = 3.65 * a.sqrt();
            (
                [0., (v - 0.5) * 0.19, 0.],
                [
                    wave(
                        [0., 0.38 * r, r * 0.52],
                        [r, 0.10 * r, 0.],
                        2.1 * r + (i % 4) as f64 * TAU / 4. + (u - 0.5) * 0.62,
                        0.65,
                    ),
                    none,
                ],
            )
        }
        2 => (
            [x, (v - 0.5) * 0.16, 0.],
            [
                wave(
                    [0., 0.95 + 0.43 * u, 0.],
                    [0., 0., 0.88 + 0.48 * u],
                    x * 1.15 + TAU * (i % 3) as f64 / 3.,
                    1.,
                ),
                wave([0., 0.35, 0.], zero, x * 0.92, 1.7),
            ],
        ),
        _ => {
            let radial = if i.is_multiple_of(4) {
                u
            } else {
                0.9 + u * 0.22
            };
            (
                [x, (q - 0.5) * 0.10, 0.],
                [
                    wave(
                        [0., 1.36 * radial, 0.],
                        [0., 0., radial],
                        x * 1.95 + (i % 2) as f64 * TAU / 2.,
                        1.5,
                    ),
                    none,
                ],
            )
        }
    };
    let size = 0.012 + 0.023 * q * q;
    (
        Transform3D::from_trs(
            Point3D::new(pos[0], pos[1], pos[2]),
            Quaternion3D::IDENTITY,
            Vector3D::new(size, size, size),
        ),
        ResidentMotion { waves },
    )
}

fn simulation(kind: usize, n: usize, resident: bool) -> Result<GameApp, String> {
    let mut app = GameApp::new(DT).map_err(|e| e.to_string())?;
    for i in 0..n {
        app.world.spawn((
            Model {
                prefab: 1,
                transform: if resident {
                    resident_particle(kind, i, n).0
                } else {
                    particle(kind, i, n, 0.)
                },
            },
            style(kind, i),
        ));
    }
    if resident {
        return Ok(app);
    }
    app.schedule.system(
        "particle-field",
        &[],
        System::write(move |world, _| {
            let Some(clock) = world.resource::<FixedTime>() else {
                return;
            };
            let time = clock.elapsed_ms() as f64 / 1000.;
            for (i, (_, model)) in world.query_mut::<Model>().enumerate() {
                model.transform = particle(kind, i, n, time);
            }
        }),
    );
    Ok(app)
}
fn dots(name: &str, capacity: u32) -> Result<GpuWorld, String> {
    let vertices = (0..6)
        .flat_map(|i| {
            let angle = |n| n as f32 * std::f32::consts::TAU / 6.;
            let p = |n| [angle(n).cos(), angle(n).sin(), 0.];
            [[0., 0., 0.], p(i), p(i + 1)].map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [0.5; 2],
                bones: [0; 8],
                weights: [1., 0., 0., 0., 0., 0., 0., 0.],
            })
        })
        .collect();
    GpuWorld::register(
        name,
        Batch {
            vertices,
            capacity,
            skin: Skin::Baked {
                joints: 1,
                palette: vec![Joint::default()],
            },
            texture: VirtualTexture {
                side: 1,
                edge: 1,
                slots: 2,
                uploads_per_frame: 1,
                root: vec![255; 4],
            },
            volume: Volume {
                origin: [-6.; 3],
                spacing: 1.5,
                size: [9; 3],
                bounces: 1,
                reflectance: 0.5,
            },
        },
        |_| None,
    )
}
struct Monitor {
    set: WorldSet<GameApp>,
    views: WorldViews,
    ids: Vec<WorldId>,
    budget: ComputeBudget,
    count: u32,
}
impl Monitor {
    fn new(prefix: &str, count: u32, workers: NonZeroUsize) -> Result<Self, String> {
        Self::configured(prefix, count, workers, false)
    }
    fn configured(
        prefix: &str,
        count: u32,
        workers: NonZeroUsize,
        resident: bool,
    ) -> Result<Self, String> {
        let mut set = WorldSet::new();
        let mut views = WorldViews::new(80 * MIB);
        let mut ids = Vec::new();
        for (i, rate) in RATES.into_iter().enumerate() {
            let id = set
                .mount(simulation(i, count as usize, resident)?)
                .map_err(|e| e.to_string())?;
            set.set_rate(id, rate).map_err(|e| e.to_string())?;
            let mut render = RenderWorld::default();
            let tag = format!("monitor/{prefix}/{i}");
            render.register(1, move |shard| {
                let world = dots(&format!("{tag}/{shard}"), count)?;
                if !resident {
                    return Ok(world);
                }
                let tracks = (0..count as usize)
                    .map(|slot| resident_particle(i, slot, count as usize).1)
                    .collect();
                world.with_resident_motion(tracks)
            })?;
            views.attach(
                &mut set,
                id,
                &format!("world{i}"),
                render,
                SceneBudget {
                    gpu_bytes: LIMITS[i] * MIB,
                    atlas_bytes: MIB,
                },
            )?;
            ids.push(id);
        }
        Ok(Self {
            set,
            views,
            ids,
            budget: ComputeBudget::new(workers),
            count,
        })
    }
    fn advance(&mut self, delta: Duration, parallel: bool) -> Result<(), String> {
        self.views
            .set_workers(parallel.then(|| self.budget.clone()));
        let reports = if parallel {
            self.set.advance_parallel(delta, &self.budget)
        } else {
            self.set.advance(delta)
        };
        for report in reports.into_values() {
            if let Some(e) = report.error {
                return Err(e.to_string());
            }
        }
        Ok(())
    }
    fn labels(&self, ui: &mut dyn Component) -> Result<(), String> {
        ui.set_input_scalar(
            "summary",
            Value::String(format!(
                "4 WORLDS      /      {} PARTICLES      /      {} CPU LANES",
                4 * self.count,
                self.budget.participants()
            )),
        );
        for (i, &id) in self.ids.iter().enumerate() {
            let app = self.set.get(id).ok_or("Missing world")?;
            ui.set_input_scalar(&format!("tick{i}"), Value::Int(app.time().tick as i64));
            ui.set_input_scalar(&format!("paused{i}"), Value::Bool(app.paused()));
            let used = self.views.reservation(id).ok_or("Missing view")?;
            let mb = (used.buffer_bytes + used.atlas_bytes) as f64 / MIB as f64;
            ui.set_input_scalar(
                &format!("memory{i}"),
                Value::String(format!("GPU reservation    {mb:.2}  /  {} MiB", LIMITS[i])),
            );
        }
        Ok(())
    }
    fn prepare(&mut self, ui: &mut dyn Component) -> Result<(), String> {
        for report in self.views.update(&self.set)?.into_values() {
            report.extraction?;
        }
        self.labels(ui)
    }
    fn bind_window(&self, ui: &mut WorldMonitor) {
        // The demo uses a fixed-capacity shard per world. The registrations
        // live for the whole window, only their instance rows change.
        ui.set_stream0(self.views.extensions(self.ids[0]));
        ui.set_stream1(self.views.extensions(self.ids[1]));
        ui.set_stream2(self.views.extensions(self.ids[2]));
        ui.set_stream3(self.views.extensions(self.ids[3]));
    }
    fn capture(&mut self, renderer: &mut Renderer, ui: &dyn Component) -> Result<Snapshot, String> {
        let (frame, reports) = self.views.frame(&self.set, renderer, ui, |r, scene| {
            r.snapshot(scene, 1440, 920, 1., &Interaction::default())
        })?;
        for report in reports.into_values() {
            report.extraction?;
        }
        Ok(frame)
    }
}

fn renderer() -> Result<Renderer, String> {
    pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(|e| e.to_string())
}

fn window(args: Args) -> Result<(), String> {
    let mut ui = WorldMonitor::new();
    let mut monitor = Monitor::configured("window", args.actors, args.workers, args.resident)?;
    monitor.prepare(&mut ui)?;
    monitor.bind_window(&mut ui);
    let owner = Rc::new(RefCell::new(monitor));
    let recorded = owner.clone();
    let toggles = owner.clone();
    let _toggle = ui
        .toggle()
        .connect_component(ui.as_weak(), move |ui, &index| {
            let mut m = toggles.borrow_mut();
            if let Some(&id) = m.ids.get(index as usize) {
                let paused = m.set.get(id).is_some_and(GameApp::paused);
                if m.set.pause(id, !paused).is_ok() {
                    ui.set_input_scalar(&format!("paused{index}"), Value::Bool(!paused));
                }
            }
        });
    let last = std::cell::Cell::new(Instant::now());
    let frames = std::cell::Cell::new(0u32);
    let failure = Rc::new(RefCell::new(None));
    let output = failure.clone();
    let _advance = ui.advance().connect_component(ui.as_weak(), move |ui, _| {
        let now = Instant::now();
        let elapsed = now.duration_since(last.replace(now));
        let mut m = owner.borrow_mut();
        if let Err(e) = m.advance(elapsed, true).and_then(|_| m.prepare(ui)) {
            *output.borrow_mut() = Some(e);
            ui.set_finished(true);
        }
        frames.set(frames.get() + 1);
        if args.close_after.is_some_and(|n| frames.get() >= n) {
            ui.set_finished(true);
        }
    });
    ui.set_live(true);
    xrack::platform::run_game_window(
        ui,
        Default::default(),
        xrack::FrameProfileOptions {
            presentation: if args.close_after.is_some() {
                xrack::PresentationProfile::PresentedAndGpu
            } else {
                Default::default()
            },
            ..Default::default()
        },
    )?;
    if let Some(e) = failure.borrow_mut().take() {
        return Err(e);
    }
    let monitor = recorded.borrow();
    for (index, &id) in monitor.ids.iter().enumerate() {
        let mut draws = 0;
        for (_, _, stats) in monitor.views.statistics(id) {
            if let Some(error) = stats.last_error {
                return Err(error);
            }
            draws += stats.draws;
        }
        println!("world {index} GPU draws {draws}");
        if args.close_after.is_some_and(|n| n > 2) && draws == 0 {
            return Err(format!("Viewport {index} never drew"));
        }
    }
    Ok(())
}
fn main() -> Result<(), String> {
    let args = Args::parse();
    if args.benchmark {
        return benchmark(&args);
    }
    if args.snapshot.is_none() {
        return window(args);
    }
    let mut demo = Monitor::configured("render", args.actors, args.workers, args.resident)?;
    let mut ui = WorldMonitor::new();
    let mut renderer = renderer()?;
    demo.advance(DT, true)?;
    demo.prepare(&mut ui)?;
    let frame = demo.capture(&mut renderer, &ui)?;
    if let Some(path) = &args.snapshot {
        frame.save_png(path)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Timings {
    simulation: Duration,
    projection: Duration,
    readback_frame: Duration,
    total: Duration,
}
fn percentile(samples: &[Timings], field: fn(&Timings) -> Duration, p: usize) -> f64 {
    let mut us = samples
        .iter()
        .map(|v| field(v).as_secs_f64() * 1e6)
        .collect::<Vec<_>>();
    us.sort_by(f64::total_cmp);
    us[(us.len() * p).div_ceil(100) - 1]
}
fn pixel_diff(a: &Snapshot, b: &Snapshot, views_only: bool) -> (u64, u64) {
    if !views_only && a.rgba == b.rgba {
        return (0, u64::from(a.width) * u64::from(a.height));
    }
    let mut changed = 0;
    let mut count = 0;
    for y in 0..a.height as usize {
        if views_only && !((142..430).contains(&y) || (550..838).contains(&y)) {
            continue;
        }
        let row = y * a.width as usize;
        let mut compare = |x: usize, len: usize| {
            let start = (row + x) * 4;
            let end = start + 4 * len;
            changed += a.rgba[start..end]
                .as_chunks::<4>()
                .0
                .iter()
                .zip(b.rgba[start..end].as_chunks::<4>().0)
                .filter(|(x, y)| x != y)
                .count() as u64;
            count += len as u64;
        };
        if views_only {
            compare(29, 680);
            compare(731, 680);
        } else {
            compare(0, a.width as usize);
        }
    }
    (changed, count)
}
fn benchmark(args: &Args) -> Result<(), String> {
    use std::fmt::Write;
    const WARMUP: u32 = 12;
    let mut renderer = renderer()?;
    let mut monitors = [
        Monitor::new("serial", args.actors, args.workers)?,
        Monitor::configured("parallel", args.actors, args.workers, args.resident)?,
    ];
    let mut screens = [WorldMonitor::new(), WorldMonitor::new()];
    let mut samples = [Vec::new(), Vec::new()];
    let mut csv =
        String::from("frame,mode,simulation_us,projection_us,render_readback_us,total_us\n");
    let info = renderer.adapter.get_info();
    println!(
        "{} {:?} | {} actors x 4 | {} lanes | {} warm-up + {} paired frames",
        info.name,
        info.backend,
        args.actors,
        monitors[1].budget.participants(),
        WARMUP,
        args.frames
    );
    let modes = if args.resident {
        ["cpu", "gpu"]
    } else {
        ["serial", "parallel"]
    };
    let mut before = [0; 2];
    let mut different = 0u64;
    let mut total = 0u64;
    let mut max_fraction = 0.0_f64;
    let traffic = |m: &Monitor| {
        m.ids.iter().flat_map(|&id| m.views.statistics(id)).fold(
            [0u64; 3],
            |[actors, tracks, passes], (_, _, s)| {
                [
                    actors + s.actor_bytes,
                    tracks + s.motion_bytes,
                    passes + s.motion_dispatches,
                ]
            },
        )
    };
    for i in 0..args.frames + WARMUP {
        let mut images = [None, None];
        for mode in if i.is_multiple_of(2) { [0, 1] } else { [1, 0] } {
            let demo = &mut monitors[mode];
            let ui = &mut screens[mode];
            let start = Instant::now();
            demo.advance(DT, args.resident || mode == 1)?;
            let simulated = Instant::now();
            demo.prepare(ui)?;
            let prepared = Instant::now();
            let image = demo.capture(&mut renderer, ui)?;
            let end = Instant::now();
            if i + 1 == WARMUP {
                before[mode] = traffic(demo)[0];
            }
            if i >= WARMUP {
                let t = Timings {
                    simulation: simulated - start,
                    projection: prepared - simulated,
                    readback_frame: end - prepared,
                    total: end - start,
                };
                samples[mode].push(t);
                writeln!(
                    csv,
                    "{},{},{},{},{},{}",
                    i - WARMUP,
                    modes[mode],
                    t.simulation.as_micros(),
                    t.projection.as_micros(),
                    t.readback_frame.as_micros(),
                    t.total.as_micros()
                )
                .map_err(|e| e.to_string())?;
            }
            images[mode] = Some(image);
        }
        let [Some(a), Some(b)] = images else {
            return Err("Missing image".into());
        };
        let (diff, count) = pixel_diff(&a, &b, args.resident);
        max_fraction = max_fraction.max(diff as f64 / count as f64);
        total += count;
        different += diff;
        if i + 1 == args.frames + WARMUP
            && let Some(path) = &args.snapshot
        {
            b.save_png(path)?;
        }
    }
    type Stage = (&'static str, fn(&Timings) -> Duration);
    let stages: [Stage; 4] = [
        ("simulation", |v| v.simulation),
        ("projection", |v| v.projection),
        ("render + readback", |v| v.readback_frame),
        ("total", |v| v.total),
    ];
    for (label, field) in stages {
        let median = |mode: usize| percentile(&samples[mode], field, 50);
        println!(
            "{label:<19} {} p50/p95 {:8.1}/{:8.1} us    {} {:8.1}/{:8.1} us   {:.2}x",
            modes[0],
            median(0),
            percentile(&samples[0], field, 95),
            modes[1],
            median(1),
            percentile(&samples[1], field, 95),
            median(0) / median(1)
        );
    }
    println!("Differing RGBA pixels across all pairs: {different}");
    if let Some(path) = &args.csv {
        std::fs::write(path, csv).map_err(|e| e.to_string())?;
    }
    println!(
        "compared {total} pixels, worst pair {:.5}%",
        max_fraction * 100.
    );
    for (index, m) in monitors.iter().enumerate() {
        let [actor, tracks, passes] = traffic(m);
        println!(
            "{} actor upload bytes after warm-up {}, track bytes {tracks}, motion dispatches {passes}",
            modes[index],
            actor - before[index]
        );
        if args.resident && index == 1 && (actor != before[index] || passes == 0) {
            return Err("Resident path did not stay on GPU".into());
        }
    }
    if args.resident && max_fraction > 0.001 {
        return Err("Motion exceeded 0.1% viewport pixel tolerance".into());
    }
    if !args.resident && different != 0 {
        return Err("Serial/parallel pixels diverged".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    type Test = Result<(), Box<dyn std::error::Error>>;
    #[test]
    fn resident_motion_matches_parallel_cpu_and_pauses_without_actor_uploads() -> Test {
        let workers = NonZeroUsize::new(4).unwrap();
        let mut cpu = Monitor::new("cpu-reference", 2048, workers)?;
        let mut gpu = Monitor::configured("gpu-reference", 2048, workers, true)?;
        let mut renderer = renderer()?;
        let mut ui = WorldMonitor::new();
        let mut paused = None;
        let mut counters = None;
        for frame in 0..10 {
            for m in [&mut cpu, &mut gpu] {
                m.set.pause(m.ids[1], (2..7).contains(&frame))?;
                m.advance(DT * 2, true)?;
                m.prepare(&mut ui)?;
            }
            let a = cpu.capture(&mut renderer, &ui)?;
            let b = gpu.capture(&mut renderer, &ui)?;
            let (changed, total) = pixel_diff(&a, &b, true);
            assert!(
                changed * 1000 <= total,
                "frame {frame}: {changed} differing pixels"
            );
            if frame == 1 {
                paused = Some(region(&b, 1));
            }
            if (2..7).contains(&frame) {
                assert!(region(&b, 1) == *paused.as_ref().unwrap());
            }
            if frame == 8 {
                assert!(region(&b, 1) != *paused.as_ref().unwrap());
            }
            let stats = gpu.views.statistics(gpu.ids[0]);
            let s = &stats[0].2;
            assert_eq!(s.motion_bytes, 2048 * 64);
            if let Some((bytes, passes)) = counters {
                assert_eq!(s.actor_bytes, bytes);
                assert!(s.motion_dispatches > passes);
            }
            counters = Some((s.actor_bytes, s.motion_dispatches));
        }
        let bad = ResidentMotion {
            waves: [MotionWave {
                phase: f32::NAN,
                ..Default::default()
            }; 2],
        };
        assert!(
            dots("invalid-motion", 1)?
                .with_resident_motion(vec![bad])
                .is_err()
        );
        assert!(
            dots("short-motion", 2)?
                .with_resident_motion(vec![ResidentMotion::default()])
                .is_err()
        );
        Ok(())
    }

    fn region(frame: &Snapshot, i: usize) -> Vec<u8> {
        let x = 29 + (i % 2) * 702;
        let y = 142 + (i / 2) * 408;
        frame
            .rgba
            .chunks_exact(frame.width as usize * 4)
            .skip(y)
            .take(288)
            .flat_map(|row| row[x * 4..(x + 680) * 4].iter().copied())
            .collect()
    }

    #[test]
    fn all_views_render_and_pause_independently_in_both_backends() -> Test {
        let doc = xrack_compiler::parse_document(
            include_str!("world_views.xr"),
            "world_views.xr",
            Some(&[]),
        )?;
        let (module, _) =
            xrack_compiler::prepare_runtime_module(&doc, "world_views.xr", Some(&[]))?;
        let mut live = xrack_interpreter::Program::from_module(&module)?.create("WorldMonitor")?;
        let mut native = WorldMonitor::new();
        let mut gpu = renderer()?;
        let mut demo = Monitor::new("parity", 2048, NonZeroUsize::new(4).unwrap())?;
        let mut serial = Monitor::new("reference", 2048, NonZeroUsize::new(4).unwrap())?;
        let mut before = None;
        for pass in 0..2 {
            if pass == 1 {
                for m in [&mut serial, &mut demo] {
                    m.set.pause(m.ids[1], true)?;
                }
            }
            serial.advance(DT * 4, false)?;
            demo.advance(DT * 4, true)?;
            serial.prepare(&mut native)?;
            let reference = serial.capture(&mut gpu, &native)?;
            demo.prepare(&mut native)?;
            demo.prepare(&mut live)?;
            let current = demo.capture(&mut gpu, &native)?;
            let script = demo.capture(&mut gpu, &live)?;
            let mut window_ui = WorldMonitor::new();
            demo.labels(&mut window_ui)?;
            demo.bind_window(&mut window_ui);
            let window = gpu.snapshot(
                &window_ui.render_shared(),
                1440,
                920,
                1.,
                &Interaction::default(),
            )?;
            assert!(
                window.rgba == current.rgba,
                "native window did not bind the same GPU worlds"
            );
            assert!(reference.rgba == current.rgba, "ECS paths diverged");
            assert!(script.rgba == current.rgba, "UI backends diverged");
            for i in 0..4 {
                let pixels = region(&current, i);
                let unique = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>();
                assert!(unique.len() > 16, "blank viewport {i}");
                if let Some(old) = &before {
                    assert_eq!(region(old, i) == pixels, i == 1);
                }
            }
            before = Some(current);
        }
        let a = Rc::new(std::cell::Cell::new(-1));
        let b = Rc::new(std::cell::Cell::new(-1));
        let p = a.clone();
        let _sub = native.toggle().connect(move |&i| p.set(i));
        let p = b.clone();
        let _sub2 = live.connect("toggle", move |args| {
            if let [Value::Int(i)] = args {
                p.set(*i);
            }
        })?;
        for i in 0..4 {
            let id = format!("hold{i}");
            native.dispatch(&id, "clicked");
            live.dispatch(&id, "clicked");
            assert_eq!((a.get(), b.get()), (i, i));
        }
        Ok(())
    }

    #[test]
    fn rejected_growth_keeps_one_view_stable_and_unload_releases_budget() -> Test {
        let mut gpu = renderer()?;
        let mut app = WorldMonitor::new();
        let mut demo = Monitor::new("admission", 512, NonZeroUsize::new(3).unwrap())?;
        demo.advance(DT * 2, true)?;
        demo.prepare(&mut app)?;
        let before = demo.capture(&mut gpu, &app)?;
        let id = demo.ids[0];
        let prior = demo.views.reservation(id).unwrap();
        let used = prior.atlas_bytes + prior.buffer_bytes;
        let limits = SceneBudget {
            gpu_bytes: used,
            atlas_bytes: prior.atlas_bytes,
        };
        assert!(
            demo.views
                .set_budget(
                    id,
                    SceneBudget {
                        gpu_bytes: used - 1,
                        ..limits
                    }
                )
                .is_err()
        );
        assert!(
            demo.views
                .set_budget(
                    id,
                    SceneBudget {
                        gpu_bytes: 80 * MIB,
                        ..limits
                    }
                )
                .is_err()
        );
        demo.views.set_budget(id, limits)?;
        demo.set.world_mut(id).unwrap().spawn((Model {
            prefab: 1,
            transform: Transform3D::IDENTITY,
        },));
        demo.advance(DT * 3, true)?;
        demo.labels(&mut app)?;
        let (image, reports) = demo.views.frame(&demo.set, &mut gpu, &app, |r, node| {
            r.snapshot(node, 1440, 920, 1., &Interaction::default())
        })?;
        assert!(
            reports[&id]
                .extraction
                .as_ref()
                .unwrap_err()
                .contains("budget")
        );
        assert_eq!(reports[&id].reservation, prior);
        assert_eq!(demo.views.extensions(id).len(), 1);
        assert!(region(&image, 0) == region(&before, 0));
        for i in 1..4 {
            assert!(reports[&demo.ids[i]].extraction.is_ok());
            assert!(region(&image, i) != region(&before, i));
        }
        demo.views.set_budget(
            id,
            SceneBudget {
                gpu_bytes: 16 * MIB,
                atlas_bytes: MIB,
            },
        )?;
        let recovered = demo.views.update(&demo.set)?;
        assert_eq!(recovered[&id].extraction.as_ref().unwrap().visible, 513);
        assert_eq!(demo.views.extensions(id).len(), 2);
        let allocated = demo.views.allocated_budget();
        demo.set.unload(id)?;
        assert_eq!(demo.views.allocated_budget(), allocated - 16 * MIB);
        assert!(demo.views.reservation(id).is_none());
        assert!(demo.views.extensions(id).is_empty());
        Ok(())
    }
}
