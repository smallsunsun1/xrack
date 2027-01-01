//! A mixed 4K workload. Treat missing GPU timestamps as missing data.
//! No screenshot download or trace file IO in the measurement interval.
mod city_simulation;
use city_load::City;
use city_ui::CityProbe;
use clap::Parser;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::PathBuf,
    time::{Duration, Instant},
};
use xrack_layout::Interaction;
use xrack_renderer_wgpu::Renderer;
use xrack_runtime::Component;
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Parser)]
struct Options {
    #[arg(long,default_value_t=120,value_parser=clap::value_parser!(u32).range(1..=36000))]
    frames: u32,
    /// Drive these existing pedestrian slots with ECS, AI, Rapier, audio and replicated motion.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u32).range(0..=1024))]
    gameplay_agents: u32,
    /// Include automatic stair sweeps for comparison with the flat-ground preset.
    #[arg(long)]
    stair_sweeps: bool,
    /// Allow stairs only for characters supported by a rigid body.
    #[arg(long, conflicts_with = "stair_sweeps")]
    supported_stairs: bool,
    /// Add gravity, a rigid road and twenty raised crossings to the physics world.
    #[arg(long)]
    terrain: bool,
    /// Run character sweeps against a common snapshot on the ECS Tokio pool.
    #[arg(long)]
    parallel_characters: bool,
    /// Limit simultaneous character work, counting the simulation thread.
    #[arg(long, requires="parallel_characters", value_parser=clap::value_parser!(u16).range(1..=256))]
    character_workers: Option<u16>,
    /// Overlap one independent simulation step with GPU work and any input delay.
    #[arg(long)]
    overlap_simulation: bool,
    /// Drop each Nth local snapshot datagram. Zero disables loss.
    #[arg(long, default_value_t = 0)]
    drop_every: u32,
    #[arg(long,default_value_t=24,value_parser=clap::value_parser!(u32).range(4..=240))]
    warmup: u32,
    #[arg(long)]
    csv: Option<PathBuf>,
    #[arg(long)]
    png: Option<PathBuf>,
    #[arg(long)]
    no_shadows: bool,
    #[arg(long)]
    no_timing: bool,
    /// Maximum submitted frames. One waits for every frame, two or three
    /// allow bounded overlap. The queue is drained before timing ends.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u32).range(1..=3))]
    in_flight: u32,
    /// Defer camera sampling using observed GPU completions (two slots).
    #[arg(long)]
    late_input: bool,
    /// Simulate an independent, latest-state camera input stream.
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..=8000))]
    input_hz: Option<u32>,
    /// Drive the camera from frame number while measuring the latest input
    /// timestamp independently. Useful for matched pixel and queue tests.
    #[arg(long)]
    fixed_route: bool,
    /// Fail if any warmed interval is longer than this many microseconds.
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..))]
    max_interval_us: Option<u32>,
    /// Disable GPU spatial light selection for parity tests.
    #[arg(long)]
    all_lights: bool,
    /// Use the driving window's complete material and local shadow settings.
    #[arg(long)]
    enhanced: bool,
    #[arg(long)]
    shadow_proxy: bool,
    /// Share per-probe point shadow checks on vegetation and building surfaces.
    #[arg(long)]
    probe_shadows: bool,
    /// Conservative point-light visibility bins per face. Preserve the full ray walk on uncertain cells.
    /// Default for enhanced quality is 12. Set 0 to disable the cache.
    #[arg(long,conflicts_with_all=["probe_shadows","all_lights"],value_parser=city_load::parse_shadow_bins)]
    shadow_bins: Option<u8>,
    /// Use the color index in directional shadow passes for comparison.
    #[arg(long)]
    color_shadow_indices: bool,
    /// Choose lower authored LODs for supporting scenery, keeping all 12 foreground rigs.
    #[arg(long, default_value_t = 1.)]
    lod_scale: f32,
    /// Diagnostic override. The full workload uses 128 moving lights.
    #[arg(long,default_value_t=128,value_parser=clap::value_parser!(u32).range(0..=128))]
    lights: u32,
    /// Diagnostic pass isolation. Exclude one named group from the viewport.
    #[arg(long)]
    omit: Option<String>,
    #[arg(long,default_value_t=2048,value_parser=clap::value_parser!(u32).range(256..=4096))]
    shadow_size: u32,
    /// Phase of the deterministic camera path, in seconds.
    #[arg(long, default_value_t = 0.)]
    offset: f32,
}
#[derive(Default)]
struct Sample {
    frame: u32,
    update: u64,
    gameplay: u64,
    phases: city_simulation::Phases,
    simulation_start: Option<Instant>,
    simulation_to_done: Option<u64>,
    encode: u64,
    wait: u64,
    completed: u64,
    interval: u64,
    pacing: u64,
    input_tick: Option<u64>,
    input_age: u64,
    cascades: u64,
    stamp: Option<u64>,
    timing: [u64; 6],
}
fn ns(d: Duration) -> u64 {
    d.as_nanos() as u64
}
fn main() -> Result {
    let mut opt = Options::parse();
    opt.shadow_bins = city_load::shadow_bins(
        opt.shadow_bins,
        opt.enhanced,
        opt.probe_shadows || opt.all_lights,
    );
    if opt.late_input && opt.in_flight != 2 {
        return Err("--late-input requires --in-flight 2".into());
    }
    if !opt.offset.is_finite() {
        return Err("non-finite phase".into());
    }
    let mut file = opt
        .csv
        .map(File::create_new)
        .transpose()?
        .map(BufWriter::new);
    let startup = Instant::now();
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    renderer.set_viewport_statistics_enabled(!opt.no_timing);
    let device_ready = Instant::now();
    let mut city = City::new("city")?;
    let city_ready = Instant::now();
    eprintln!(
        "enhanced={} shadow_bins={}",
        opt.enhanced,
        opt.shadow_bins.unwrap_or(0)
    );
    if opt.all_lights {
        for group in &city.groups {
            group.gpu.set_light_grid(false)?;
        }
    }
    if opt.probe_shadows {
        for g in &city.groups {
            if !matches!(g.name, "pedestrians" | "crowd") {
                g.gpu.set_probe_shadows(true)?;
            }
        }
    }
    if opt.shadow_proxy {
        for g in &city.groups {
            if g.triangles.len() > 1 {
                g.gpu.set_shadow_lod((g.triangles.len() - 1) as u8)?;
            }
        }
    }
    let mut app = CityProbe::new();
    if let Some(name) = &opt.omit {
        let count = city.groups.len();
        city.groups.retain(|g| g.name != name);
        if city.groups.len() == count {
            return Err("unknown group".into());
        }
    }
    for g in &city.groups {
        g.gpu.set_lod_scale(opt.lod_scale)?;
        g.gpu.set_shadow_vertex_reuse(!opt.color_shadow_indices)?;
        if let Some(side) = opt.shadow_bins {
            g.gpu.set_shadow_bins(side)?;
        }
    }
    if opt.gameplay_agents == 0
        && (opt.stair_sweeps || opt.supported_stairs || opt.terrain || opt.parallel_characters)
    {
        return Err("Terrain and stair options require gameplay agents".into());
    }
    if opt.gameplay_agents == 0 && opt.drop_every != 0 {
        return Err("--drop-every requires gameplay agents".into());
    }
    if opt.overlap_simulation && opt.gameplay_agents == 0 {
        return Err("--overlap-simulation requires gameplay agents".into());
    }
    let runtime = opt
        .overlap_simulation
        .then(|| tokio::runtime::Builder::new_current_thread().build())
        .transpose()?;
    let mut game = (opt.gameplay_agents != 0)
        .then(|| {
            city_simulation::Driver::new(
                &city,
                city_simulation::Config {
                    count: opt.gameplay_agents as usize,
                    lost_every: opt.drop_every,
                    stair_sweeps: opt.stair_sweeps || opt.supported_stairs,
                    step_requires_support: opt.supported_stairs,
                    terrain: opt.terrain,
                    parallel: opt.parallel_characters,
                    workers: opt
                        .character_workers
                        .map(usize::from)
                        .and_then(std::num::NonZeroUsize::new),
                },
                runtime.as_ref().map(|r| r.handle()),
            )
        })
        .transpose()?;
    app.set_extensions(city.names());
    app.set_cast(!opt.no_shadows);
    app.set_atlas(opt.shadow_size.into());
    let mut pipeline =
        xrack_renderer_wgpu::OffscreenQueue::new(&renderer, [3840, 2160], opt.in_flight as usize)?;
    let mut rows = Vec::with_capacity((opt.frames + opt.warmup) as usize);
    let configured = Instant::now();
    let mut last_done = configured;
    let mut first_stamp = None;
    let mut last = 0;
    let mut measured = Instant::now();
    let epoch = measured;
    let mut pacer = xrack_renderer_wgpu::OffscreenPacer::default();
    for i in 0..opt.frames + opt.warmup {
        let before = renderer.scene_shadow_passes();
        let ready = Instant::now();
        if opt.late_input
            && let Some(deadline) = pacer.input_deadline()
        {
            // Only the headless producer sleeps. On macOS a single long
            // sleep may be coalesced by several ms. Recheck the absolute
            // deadline after shorter waits, without spinning.
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                if left <= Duration::from_micros(150) {
                    std::thread::sleep(left);
                    break;
                }
                std::thread::sleep(left * 2 / 3);
            }
        }
        if let Some(simulation) = game.as_mut() {
            simulation.collect()?;
        }
        let start = if opt.late_input || opt.overlap_simulation {
            Instant::now()
        } else {
            ready
        };
        let elapsed = ns(start - epoch);
        // Sample the newest generated tick. Do not queue stale pointer moves
        // or adjust the simulation time when the renderer falls behind.
        let tick = opt
            .input_hz
            .map(|hz| elapsed * u64::from(hz) / 1_000_000_000);
        let (input_age, motion) = match (tick, opt.input_hz) {
            (Some(tick), Some(hz)) => (
                elapsed - (tick * 1_000_000_000).div_ceil(u64::from(hz)),
                0.75 * (tick as f64 * 2. / f64::from(hz)).sin(),
            ),
            _ => (0, 0.),
        };
        let t = opt.offset + i as f32 / 60.;
        let motion = if opt.fixed_route {
            (f64::from(t) * 2.).sin() * 0.75
        } else {
            motion
        };
        let drain = i + 1 == opt.warmup + opt.frames;
        let (phases, simulation_start) = if let Some(simulation) = game.as_mut() {
            let (elapsed, at) = simulation.apply(&mut city)?;
            // The current poses now belong to the render thread. The AI
            // has no camera dependency and can use the encoding interval
            // without queuing another frame or consuming future input.
            if !drain && opt.late_input {
                simulation.advance()?;
            }
            (elapsed, Some(at))
        } else {
            (Default::default(), None)
        };
        let (track, pan) = city.update_lit(t, opt.lights as usize)?;
        if opt.enhanced {
            for g in &city.groups {
                city_load::Effects::ALL.apply(&g.gpu, Some(g.kind), t)?;
            }
        }
        app.set_track(track);
        app.set_pan(pan + motion);
        let scene = app.render_shared();
        if i == 0 {
            let view = scene.child_at(0).ok_or("no viewport")?;
            if let Some(xrack_runtime::PropertyRef::SceneObjects(data)) =
                view.properties.get("model")
            {
                eprintln!(
                    "receivers={} draws={:?}",
                    data.objects().len(),
                    data.objects()
                        .iter()
                        .map(|o| o.id.clone())
                        .collect::<Vec<_>>()
                );
            }
        }
        let updated = Instant::now();
        pipeline.submit(
            &mut renderer,
            &scene,
            4.,
            &Interaction::default(),
            (i as usize, start),
        )?;
        let submitted = Instant::now();
        if i == 0 {
            first_stamp = renderer.viewport_statistics().map(|v| v.frame);
        }
        rows.push(Sample {
            frame: i,
            pacing: ns(start - ready),
            input_tick: tick,
            input_age,
            update: ns(updated - start),
            gameplay: phases.elapsed(),
            phases,
            simulation_start,
            encode: ns(submitted - updated),
            cascades: renderer.scene_shadow_passes() - before,
            ..Default::default()
        });
        // With immediate input, let command encoding keep the host CPU
        // until submission. The full GPU interval is available for the AI.
        if !drain
            && !opt.late_input
            && let Some(simulation) = game.as_mut()
        {
            simulation.advance()?;
        }
        while !pipeline.is_empty() && (drain || pipeline.is_full()) {
            let wait = Instant::now();
            let ((index, started), size) = pipeline
                .retire(Duration::from_secs(30), |tag, frame| {
                    (tag, frame.texture().size())
                })?
                .ok_or("queue empty")?;
            let done = Instant::now();
            if opt.late_input && !pipeline.is_empty() {
                pacer.observe(start, submitted, done);
            }
            if size.width != 3840 || size.height != 2160 {
                return Err("resolution changed".into());
            }
            // Measure from the last warm-up completion, keeping the queue
            // populated across the boundary. Never discard the slowest frame.
            if index + 1 == opt.warmup as usize {
                measured = done;
            }
            let row = &mut rows[index];
            row.wait = ns(done - wait);
            row.completed = ns(done - started);
            row.simulation_to_done = row.simulation_start.map(|at| ns(done - at));
            row.interval = ns(done - last_done);
            last_done = done;
            if !opt.no_timing {
                renderer.poll_viewport_gpu_timing();
                if let Some(g) = renderer.viewport_statistics().and_then(|v| v.gpu.as_ref())
                    && g.frame > last
                    && !g.truncated
                    && let Some(v) = g.views.first()
                {
                    last = g.frame;
                    let Some(index) = first_stamp.and_then(|n| g.frame.checked_sub(n)) else {
                        continue;
                    };
                    let Some(row) = rows.get_mut(index as usize) else {
                        return Err("GPU sample has an invalid frame ID".into());
                    };
                    row.stamp = Some(last);
                    row.timing[0] = v.gpu_nanos;
                    for pass in &v.passes {
                        let k = match pass.name.as_str() {
                            "XRack 3D viewport" => 1,
                            "XRack 3D shadow depth" | "cull_casters" => 2,
                            "animate" | "animate_rig" | "assemble" | "classify" | "compact"
                            | "mask_bins" | "prefix_bins" | "scatter_bins" | "elect_poses"
                            | "sample_poses" | "sample_rigs" | "assemble_rigs" => 3,
                            "voxelize"
                            | "voxelize_view"
                            | "restore_owners"
                            | "merge_occupants"
                            | "select_occupants"
                            | "clear_bricks"
                            | "gather_occupancy"
                            | "distribute_occupancy"
                            | "resolve_occupancy" => 4,
                            "build_shadow_bounds"
                            | "cache_light_shadows"
                            | "inject"
                            | "accumulate"
                            | "propagate"
                            | "build_light_grid" => 5,
                            _ => continue,
                        };
                        row.timing[k] += pass.gpu_nanos;
                    }
                    if row.frame == opt.warmup {
                        eprintln!(
                            "passes={:?}",
                            v.passes
                                .iter()
                                .map(|p| (&p.name, p.count))
                                .collect::<Vec<_>>()
                        );
                    }
                }
            }
        }
    }
    // Keep startup and warmup out of the steady-state timing distribution.
    // A worker may build the simulation concurrently with the first draw.
    println!(
        "startup device_ns={} city_ns={} configure_ns={} first_retired_ns={} warmup_end_ns={}",
        ns(device_ready - startup),
        ns(city_ready - device_ready),
        ns(configured - city_ready),
        ns(configured - startup) + rows[0].interval,
        ns(measured - startup)
    );
    let rows = &rows[opt.warmup as usize..];
    let seconds = (last_done - measured).as_secs_f64();
    let lights = opt.lights;
    let population = city
        .groups
        .iter()
        .map(|g| g.frame.actors.len())
        .sum::<usize>();
    let mut visible = 0;
    let mut casters = 0;
    for g in &city.groups {
        let s = g.gpu.statistics();
        println!(
            "{} count={} triangles={:?} visible={} coarse={} poses={} draws={} casters={} probes={} error={:?}",
            g.name,
            g.frame.actors.len(),
            g.triangles,
            s.visible,
            s.coarse_instances,
            s.sampled_poses,
            s.draws,
            s.native_shadow_casters,
            s.probe_updates,
            s.last_error
        );
        if s.last_error.is_some()
            || s.draws != u64::from(opt.frames + opt.warmup)
            || (g.name == "pedestrians" && s.sampled_poses != 12)
            || (!opt.all_lights && lights > 8 && s.light_grid_updates != s.draws)
            || (opt.shadow_bins.is_some() && lights > 8 && s.shadow_bound_updates != s.draws)
            || (opt.probe_shadows
                && s.rigid
                && !opt.all_lights
                && lights > 8
                && s.shadow_grid_updates == 0)
            || s.visible == 0
            || s.light_peers != city.groups.len() - 1
        {
            return Err(format!("incomplete batch {s:?}").into());
        }
        println!(
            "geometry={} visible_per_lod={:?} color_triangles={} light_grid_updates={} shadow_grid_updates={} shadow_bound_updates={} shadow_vertices={} shadow_index_bytes={} shared_shadow_bounds={} light_merge_dispatches={}",
            g.name,
            &s.visible_per_range[..g.triangles.len()],
            s.color_triangles,
            s.light_grid_updates,
            s.shadow_grid_updates,
            s.shadow_bound_updates,
            s.shadow_vertices,
            s.shadow_index_bytes,
            s.shared_shadow_bounds,
            s.light_merge_dispatches
        );
        if s.visible_per_range.iter().sum::<u32>() != s.visible || s.color_triangles == 0 {
            return Err("missing geometry feedback".into());
        }
        visible += s.visible;
        casters += s.native_shadow_casters;
    }
    let passes = rows.iter().map(|r| r.cascades).sum::<u64>();
    if !opt.no_shadows && (casters as usize != population || rows.iter().any(|r| r.cascades != 3)) {
        return Err("missing cascades or incomplete submission".into());
    }
    println!(
        "in_flight={} late_input={} input_hz={:?} shadow_proxy={} probe_shadows={} lod_scale={}",
        opt.in_flight,
        opt.late_input,
        opt.input_hz,
        opt.shadow_proxy,
        opt.probe_shadows,
        opt.lod_scale
    );
    println!(
        "adapter={:?} output=3840x2160 population={population} lights={lights} visible={visible} shadow_casters={casters} shadow_passes={passes} atlas_bytes={} memory={:?} frames={} fps={:.2}",
        renderer.adapter.get_info().name,
        renderer.scene_draw_stats().shadow_atlas_bytes,
        renderer.world_memory_usage(),
        rows.len(),
        opt.frames as f64 / seconds
    );
    println!(
        "fixed_route={} offset={} warmup={} shadow_size={} simulation_agents={} input_clock=sampled",
        opt.fixed_route, opt.offset, opt.warmup, opt.shadow_size, opt.gameplay_agents
    );
    println!(
        "character_workers={}",
        opt.character_workers
            .map_or_else(|| "default".into(), |n| n.to_string())
    );
    if let Some(out) = &mut file {
        writeln!(
            out,
            "frame,update_ns,encode_ns,wait_ns,completed_ns,shadow_passes,gpu_frame,gpu_ns,viewport_ns,shadow_ns,pose_ns,voxel_ns,gi_ns,interval_ns,pacing_ns,input_tick,input_age_ns,input_to_done_ns,gameplay_ns,simulation_to_done_ns,worker_dispatch_ns,ecs_ns,physics_ns,replication_ns,audio_ns,pose_upload_ns"
        )?;
        for r in rows {
            write!(
                out,
                "{},{},{},{},{},{},",
                r.frame, r.update, r.encode, r.wait, r.completed, r.cascades
            )?;
            if let Some(id) = r.stamp {
                write!(out, "{id}")?;
                for n in r.timing {
                    write!(out, ",{n}")?;
                }
            } else {
                write!(out, ",,,,,,")?;
            }
            write!(out, ",{},{}", r.interval, r.pacing)?;
            if let Some(tick) = r.input_tick {
                write!(out, ",{tick},{},{}", r.input_age, r.input_age + r.completed)?;
            } else {
                write!(out, ",,,")?;
            }
            write!(out, ",{},", r.gameplay)?;
            if let Some(simulation) = r.simulation_to_done {
                let p = r.phases;
                writeln!(
                    out,
                    "{simulation},{},{},{},{},{},{}",
                    p.dispatch, p.ecs, p.physics, p.replication, p.audio, p.publish
                )?;
            } else {
                writeln!(out, ",,,,,,")?;
            }
        }
        out.flush()?;
    }
    if let Some(simulation) = &game {
        simulation.report();
    }
    for (key, mut v) in [
        (
            "gameplay",
            rows.iter()
                .filter(|r| r.gameplay > 0)
                .map(|r| r.gameplay)
                .collect::<Vec<_>>(),
        ),
        (
            "interval",
            rows.iter().map(|r| r.interval).collect::<Vec<_>>(),
        ),
        (
            "completed",
            rows.iter().map(|r| r.completed).collect::<Vec<_>>(),
        ),
        (
            "input_to_done",
            rows.iter()
                .filter(|r| r.input_tick.is_some())
                .map(|r| r.input_age + r.completed)
                .collect(),
        ),
        (
            "gpu",
            rows.iter()
                .filter(|r| r.stamp.is_some())
                .map(|r| r.timing[0])
                .collect(),
        ),
    ] {
        if v.is_empty() {
            continue;
        }
        v.sort_unstable();
        let pct = |p: usize| v[(v.len() * p).div_ceil(100) - 1] as f64 / 1e6;
        println!(
            "{key} frames={} p50={:.3} p95={:.3} p99={:.3} max={:.3} over_60hz={}",
            v.len(),
            pct(50),
            pct(95),
            pct(99),
            pct(100),
            v.iter().filter(|&&n| n > 16_666_666).count()
        );
    }
    if let Some(p) = opt.png {
        let image = renderer.snapshot(
            &app.render_shared(),
            3840,
            2160,
            4.,
            &Interaction::default(),
        )?;
        image.write_png(File::create_new(p)?)?;
    }
    if let Some(limit) = opt.max_interval_us {
        let over = rows
            .iter()
            .filter(|s| s.interval > u64::from(limit) * 1000)
            .count();
        if over > 0 {
            return Err(format!("{over} completed frame intervals exceeded {limit} us").into());
        }
    }
    Ok(())
}
