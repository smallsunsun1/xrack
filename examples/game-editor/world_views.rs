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

const DT: Duration = Duration::from_millis(20);
const RATES: [u16; 4] = [100, 150, 75, 50];
const MIB: u64 = 1 << 20;
const LIMITS: [u64; 4] = [16, 24, 20, 16];

#[derive(Parser)]
struct Args {
    #[arg(long)]
    benchmark: bool,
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
            let radial = if i % 4 == 0 { u } else { 0.9 + u * 0.22 };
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
fn simulation(kind: usize, n: usize) -> Result<GameApp, String> {
    let mut app = GameApp::new(DT).map_err(|e| e.to_string())?;
    for i in 0..n {
        app.world.spawn((
            Model {
                prefab: 1,
                transform: particle(kind, i, n, 0.),
            },
            style(kind, i),
        ));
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
        let mut set = WorldSet::new();
        let mut views = WorldViews::new(80 * MIB);
        let mut ids = Vec::new();
        for (i, rate) in RATES.into_iter().enumerate() {
            let id = set
                .mount(simulation(i, count as usize)?)
                .map_err(|e| e.to_string())?;
            set.set_rate(id, rate).map_err(|e| e.to_string())?;
            let mut render = RenderWorld::default();
            let tag = format!("monitor/{prefix}/{i}");
            render.register(1, move |shard| dots(&format!("{tag}/{shard}"), count))?;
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
    fn labels(&self, ui: &mut dyn Component, live: bool) -> Result<(), String> {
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
            if live {
                ui.set_input_scalar(
                    &format!("stream{i}"),
                    Value::StringList(self.views.extensions(id)),
                );
            }
        }
        Ok(())
    }
    fn prepare(&mut self, ui: &mut dyn Component, live: bool) -> Result<(), String> {
        for report in self.views.update(&self.set)?.into_values() {
            report.extraction?;
        }
        self.labels(ui, live)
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
    let mut monitor = Monitor::new("window", args.actors, args.workers)?;
    monitor.prepare(&mut ui, true)?;
    let owner = Rc::new(RefCell::new(monitor));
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
        if let Err(e) = m.advance(elapsed, true).and_then(|_| m.prepare(ui, true)) {
            *output.borrow_mut() = Some(e);
            ui.set_finished(true);
        }
        frames.set(frames.get() + 1);
        if args.close_after.is_some_and(|n| frames.get() >= n) {
            ui.set_finished(true);
        }
    });
    ui.set_live(true);
    xrack::run(ui)?;
    let result = failure.borrow_mut().take();
    result.map_or(Ok(()), Err)
}
fn main() -> Result<(), String> {
    let args = Args::parse();
    if args.benchmark {
        return benchmark(&args);
    }
    if args.snapshot.is_none() {
        return window(args);
    }
    let mut demo = Monitor::new("render", args.actors, args.workers)?;
    let mut ui = WorldMonitor::new();
    let mut renderer = renderer()?;
    demo.advance(DT, true)?;
    demo.prepare(&mut ui, false)?;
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
fn benchmark(args: &Args) -> Result<(), String> {
    use std::fmt::Write;
    const WARMUP: u32 = 12;
    let mut renderer = renderer()?;
    let mut monitors = [
        Monitor::new("serial", args.actors, args.workers)?,
        Monitor::new("parallel", args.actors, args.workers)?,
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
    let mut different = 0u64;
    for i in 0..args.frames + WARMUP {
        let mut images = [None, None];
        for mode in if i % 2 == 0 { [0, 1] } else { [1, 0] } {
            let demo = &mut monitors[mode];
            let ui = &mut screens[mode];
            let start = Instant::now();
            demo.advance(DT, mode == 1)?;
            let simulated = Instant::now();
            demo.prepare(ui, false)?;
            let prepared = Instant::now();
            let image = demo.capture(&mut renderer, ui)?;
            let end = Instant::now();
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
                    if mode == 0 { "serial" } else { "parallel" },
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
        if a.rgba != b.rgba {
            different += a
                .rgba
                .chunks_exact(4)
                .zip(b.rgba.chunks_exact(4))
                .filter(|(x, y)| x != y)
                .count() as u64;
        }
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
            "{label:<19} serial p50/p95 {:8.1}/{:8.1} us    parallel {:8.1}/{:8.1} us   {:.2}x",
            median(0),
            percentile(&samples[0], field, 95),
            median(1),
            percentile(&samples[1], field, 95),
            median(0) / median(1)
        );
    }
    println!("Differing RGBA pixels across all pairs: {different}");
    if let Some(path) = &args.csv {
        std::fs::write(path, csv).map_err(|e| e.to_string())?;
    }
    if different != 0 {
        return Err("Serial/parallel pixels diverged".into());
    }
    Ok(())
}
