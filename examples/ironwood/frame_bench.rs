//! Fixed-clock Ironwood replay. Time one complete simulation/layout/draw/wait
//! interval, with no PNG encoding, readback or query parsing inside it.
use clap::Parser;
use std::{
    error::Error,
    path::PathBuf,
    time::{Duration, Instant},
};
use xrack_renderer_wgpu::Renderer;
use xrack_testing::{ContactButton, ContactPhase, PointerDevice, PointerStep, Size, UiDriver};

#[cfg(feature = "live-ui")]
use ironwood_ui_live as ironwood_ui;

type Game = UiDriver<ironwood_ui::Ironwood>;
type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, clap::ValueEnum)]
enum Triangles {
    Auto,
    Hardware,
    Hybrid,
}
impl From<Triangles> for xrack_renderer_wgpu::gpu_world::TrianglePath {
    fn from(value: Triangles) -> Self {
        match value {
            Triangles::Auto => Self::Auto,
            Triangles::Hardware => Self::Hardware,
            Triangles::Hybrid => Self::Hybrid,
        }
    }
}
#[derive(Parser)]
struct Args {
    /// Step on the window thread instead of preparing the next battle tick concurrently.
    #[arg(long)]
    inline_simulation: bool,
    /// Upload CPU-composed joint palettes, leaving vertex skinning unchanged.
    #[arg(long)]
    cpu_palettes: bool,
    /// Select the same rendering preset as the native game window.
    #[arg(long)]
    quality: Option<xrack_renderer_wgpu::RenderQuality>,
    /// Compare the shared primary geometry path without changing the game.
    #[arg(long, value_enum, default_value = "auto")]
    triangles: Triangles,
    /// Profile the automatic native geometry choice on the actual GPU.
    #[arg(long)]
    calibrate_triangles: bool,
    #[arg(long, default_value_t = 24)]
    warmup: u32,
    #[arg(long, default_value_t = 96)]
    frames: u32,
    #[arg(long)]
    uhd: bool,
    /// Use the native benchmark orders, interpolated poses and single camera cut.
    #[arg(long)]
    window_replay: bool,
    /// Repeat a four-seat fight on fixed ticks, with no network timing jitter.
    #[arg(long,requires_all=["window_replay","uhd"],value_parser=clap::value_parser!(u16).range(8..=96))]
    battle_size: Option<u16>,
    /// Emit per-step battle workload and nested CPU stage times after draining.
    #[arg(long, requires = "battle_size", conflicts_with = "queue_depth")]
    battle_csv: Option<PathBuf>,
    /// Reproduce the physical output surface and integer DPI scale, e.g. 3456x2168@2.
    #[arg(long, requires="window_replay", value_parser=parse_surface)]
    surface: Option<Surface>,
    /// Compare with individually isolated opacity layers.
    #[arg(long)]
    isolate_opacity: bool,
    /// Draw interpolated frames between 20 Hz simulation steps. The skip,
    /// warmup and measurement lengths remain simulation steps.
    #[arg(long, requires="window_replay",value_parser=clap::value_parser!(u8).range(1..=12))]
    samples_per_tick: Option<u8>,
    /// Report successive CPU observations of completed offscreen fences.
    /// Buffer timestamps until the timed run has drained.
    #[arg(long, conflicts_with_all=["capture","profile"])]
    retire_trace: bool,
    /// Record 3D pass timestamps in a queued replay without inspecting draw commands.
    #[arg(long, requires="queue_depth", conflicts_with_all=["capture","profile"])]
    pass_csv: Option<PathBuf>,
    /// Record one of every N measured frames.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u64).range(1..))]
    pass_interval: u64,
    /// Collect diagnostic per-pass timings in a separate run.
    #[arg(long)]
    profile: bool,
    /// Save every measured frame as unpadded RGBA8, outside the timer.
    #[arg(long)]
    capture: Option<PathBuf>,
    /// Pipe queued RGBA8 frames to an encoder instead of reporting timings.
    #[arg(long,requires="queue_depth",conflicts_with_all=["capture","retire_trace","pass_csv","profile"])]
    rgba_stream: bool,
    #[arg(long, default_value_t = 101)]
    skip: u32,
    /// Use a bounded ring for throughput. Zero measures serial completion latency.
    #[arg(long, default_value_t=0, value_parser=clap::value_parser!(u8).range(0..=3),conflicts_with="profile")]
    queue_depth: u8,
}
#[derive(Clone, Copy)]
struct Surface {
    size: [u32; 2],
    scale: u32,
}

fn parse_surface(s: &str) -> std::result::Result<Surface, Box<dyn Error + Send + Sync>> {
    let (size, scale) = s.split_once('@').ok_or("expected WIDTHxHEIGHT@SCALE")?;
    let (width, height) = size.split_once('x').ok_or("expected WIDTHxHEIGHT@SCALE")?;
    let surface = Surface {
        size: [width.parse()?, height.parse()?],
        scale: scale.parse()?,
    };
    if !(1..=8).contains(&surface.scale) || !surface.size.iter().all(|n| (1..=8192).contains(n)) {
        return Err("surface dimensions must be 1..=8192 and scale 1..=8".into());
    }
    Ok(surface)
}

fn click(game: &mut Game, button: ContactButton, at: [f32; 2]) -> Result<()> {
    for phase in [ContactPhase::Down, ContactPhase::Up] {
        game.dispatch_pointer_event(PointerStep {
            contact: 1,
            device: PointerDevice::Mouse,
            button,
            phase,
            at,
        })?;
    }
    Ok(())
}
fn replay(game: &mut Game) -> Result<()> {
    // Same minimap order as the GPU interaction test. Send units across
    // the map into the other faction, then center the camera on the hero.
    for index in [7, 0, 3] {
        if index == 3 {
            game.click("key-1");
        }
        click(
            game,
            ContactButton::Primary,
            [
                951. + 89. * (index % 4) as f32,
                583. + 49. * (index / 4) as f32,
            ],
        )?;
    }
    click(game, ContactButton::Secondary, [194., 623.])?;
    if game.component().get_last_order() != "map-order" {
        return Err("minimap order failed".into());
    }
    Ok(())
}

fn save(
    gpu: &Renderer,
    target: &wgpu::Texture,
    path: Option<PathBuf>,
    preview: Option<&Game>,
) -> Result<()> {
    let stride = target.width() * 4;
    let size = u64::from(stride) * u64::from(target.height());
    let dst = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &dst,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        target.size(),
    );
    gpu.queue.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    dst.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let data = dst.slice(..).get_mapped_range()?;
    let Some(path) = path else {
        use std::io::Write;
        std::io::stdout().lock().write_all(&data)?;
        return Ok(());
    };
    std::fs::write(&path, &data)?;
    if let Some(game) = preview {
        xrack_renderer_wgpu::Snapshot {
            width: target.width(),
            height: target.height(),
            rgba: data.to_vec(),
            layout: game.layout().clone(),
        }
        .save_png(path.with_extension("png"))?;
    }
    drop(data);
    dst.unmap();
    Ok(())
}

fn throughput(
    gpu: &mut Renderer,
    game: &mut Game,
    args: &Args,
    Surface { size, scale }: Surface,
) -> Result<()> {
    use xrack_renderer_wgpu::OffscreenQueue;
    if args.frames == 0 {
        return Err("at least one frame is required".into());
    }
    let mut ring = OffscreenQueue::new(gpu, size, args.queue_depth.into())?;
    let samples = u32::from(args.samples_per_tick.unwrap_or(1));
    let warmup = args.warmup.checked_mul(samples).ok_or("warmup overflow")?;
    let frames = args
        .frames
        .checked_mul(samples)
        .ok_or("frame count overflow")?;
    let first = args.skip.checked_add(warmup).ok_or("step overflow")?;
    let stop = first.checked_add(frames).ok_or("step overflow")?;
    let mut retired = Vec::new();
    if args.retire_trace {
        retired.try_reserve_exact(frames as usize)?;
    }
    let mut last = args.skip;
    let mut retire =
        |ring: &mut OffscreenQueue<u32>, game: &Game, renderer: &Renderer| -> Result<()> {
            ring.retire(Duration::from_secs(60), |tick, frame| -> Result<()> {
                if tick != last + 1 {
                    return Err("out-of-order presentation".into());
                }
                last = tick;
                if args.retire_trace && tick > first {
                    retired.push(Instant::now());
                }
                if tick > first && (args.rgba_stream || args.capture.is_some()) {
                    save(
                        renderer,
                        frame.texture(),
                        args.capture
                            .as_ref()
                            .map(|dir| dir.join(format!("{tick}.rgba"))),
                        (tick == stop).then_some(game),
                    )?;
                }
                Ok(())
            })?
            .ok_or("empty queue")??;
            Ok(())
        };
    let passes = args
        .pass_csv
        .as_ref()
        .map(|_| xrack_renderer_wgpu::GpuPassCapture::default());
    let mut timings = Vec::new();
    if args.retire_trace {
        timings.try_reserve_exact(frames as usize)?;
    }
    let mut begin = None;
    for tick in 1..=stop {
        let start = (args.retire_trace && tick > first).then(Instant::now);
        if tick == first + 1 {
            begin = Some(Instant::now());
        }
        replay_input(game, tick, args);
        let dt = if tick <= args.skip {
            Duration::from_millis(50)
        } else {
            // Difference of adjacent boundaries avoids 120 Hz clock drift.
            let part = (tick - args.skip - 1) % samples;
            let at = |i: u32| 50_000_000 * u64::from(i) / u64::from(samples);
            Duration::from_nanos(at(part + 1) - at(part))
        };
        game.advance_frame(dt);
        if tick <= args.skip {
            continue;
        }
        let updated = start.map(|_| Instant::now());
        if ring.is_full() {
            retire(&mut ring, game, gpu)?;
        }
        let recording = start.map(|_| {
            (
                Instant::now(),
                xrack_renderer_wgpu::PipelineActivity::current(),
            )
        });
        if let Some(passes) = &passes {
            passes.sample(
                gpu,
                u64::from(tick.saturating_sub(first)),
                args.pass_interval,
            );
        }
        let mut submit = || {
            ring.submit_with_layout(
                gpu,
                game.scene(),
                game.layout(),
                scale as f32,
                game.input(),
                tick,
            )
        };
        let stages = if recording.is_some() {
            let (result, sample) = xrack_renderer_wgpu::measure_encoding(submit);
            result?;
            sample
        } else {
            submit()?;
            Default::default()
        };
        if let (Some(start), Some(updated), Some((record, initial))) = (start, updated, recording) {
            let elapsed = record.elapsed();
            let pso = xrack_renderer_wgpu::PipelineActivity::current().since(initial);
            timings.push((
                (updated - start).as_nanos(),
                (record - updated).as_nanos(),
                elapsed.as_nanos(),
                pso,
                stages,
                gpu.scene_draw_stats().last_forward_lights,
            ));
        }
        if tick == first || tick == stop {
            while !ring.is_empty() {
                retire(&mut ring, game, gpu)?;
            }
        }
    }
    let elapsed = begin.ok_or("empty run")?.elapsed();
    if let Some((passes, path)) = passes.zip(args.pass_csv.as_ref()) {
        gpu.poll_viewport_gpu_timing();
        let mut timeline = path.as_os_str().to_os_string();
        timeline.push(".gpu.csv");
        passes.write_timeline(std::io::BufWriter::new(std::fs::File::create(timeline)?))?;
        passes.write_csv(std::io::BufWriter::new(std::fs::File::create(path)?))?;
    }
    if last != stop {
        return Err("missing frames".into());
    }
    // A two-slot retire observation for frame i includes the producer's
    // work on a later frame. Keep that work on its own original frame ID.
    if !timings.is_empty() {
        eprintln!(
            "encoding_fields,frame,ui_group_hits,ui_group_builds,{}",
            xrack_renderer_wgpu::EncodingSample::COLUMNS
        );
    }
    for (i, (update, wait, draw, pso, stages, lights)) in timings.iter().enumerate() {
        eprintln!(
            "encoding,{},{},{},{}",
            i + 1,
            pso.ui_group_hits,
            pso.ui_group_builds,
            stages
        );
        let j = i as u32;
        eprintln!("forward_lights,{},{}", j + 1, lights);
        eprintln!(
            "producer,{},{},{},{update},{wait},{draw},{},{},{},{}",
            j + 1,
            args.skip + args.warmup + j / samples + 1,
            j % samples,
            pso.requests,
            pso.creations,
            pso.request_ns,
            pso.creation_ns
        );
    }
    // No predecessor for the first measured frame. Never mix warmup
    // or readback into the interval distribution.
    for (i, pair) in retired.windows(2).enumerate() {
        let frame = i as u32 + 1;
        let step = args.skip + args.warmup + frame / samples + 1;
        eprintln!(
            "retire,{},{},{},{}",
            frame + 1,
            step,
            frame % samples,
            (pair[1] - pair[0]).as_nanos()
        );
    }
    if args.capture.is_none() && !args.rgba_stream {
        println!("depth,frames,elapsed_ns,fps");
        println!(
            "{},{},{},{}",
            args.queue_depth,
            frames,
            elapsed.as_nanos(),
            f64::from(frames) / elapsed.as_secs_f64()
        );
    }
    Ok(())
}
fn replay_input(game: &mut Game, tick: u32, args: &Args) {
    if !args.window_replay && (tick == 134 || tick == 183) {
        game.click("hero-select");
        game.click("hero-select");
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args.rgba_stream && args.queue_depth == 0 {
        return Err("--rgba-stream requires a positive --queue-depth".into());
    }
    if args.retire_trace && args.queue_depth == 0 {
        return Err("--retire-trace requires a positive --queue-depth".into());
    }
    if args.samples_per_tick.is_some() && args.queue_depth == 0 {
        return Err("--samples-per-tick requires a positive --queue-depth".into());
    }
    let trace = args
        .battle_csv
        .as_ref()
        .map(|_| std::rc::Rc::new(std::cell::Cell::new(ironwood_game::BattleSample::default())));
    let mut samples = Vec::new();
    let (mut app, _session) = if let Some(n) = args.battle_size {
        if let Some(trace) = &trace {
            ironwood_game::measured_battle_replay(n, trace.clone())?
        } else {
            ironwood_game::battle_replay(n)?
        }
    } else {
        ironwood_game::play(args.uhd, None, Some(33471), None)?
    };
    app.set_threaded_simulation(!args.inline_simulation);
    if args.window_replay {
        app.set_smooth_motion(true);
        app.set_benchmark_windowed(true);
        // The GameClock owns the camera cut. The driver decides when to stop.
        app.set_benchmark_ticks(i64::MAX);
        if args.battle_size.is_none() {
            ironwood_game::issue_benchmark_orders(&mut app)?;
        }
    }
    let scale = if args.uhd { 3 } else { 1 };
    let surface = args.surface.unwrap_or(Surface {
        size: [1280 * scale, 720 * scale],
        scale,
    });
    let Surface {
        size: [width, height],
        scale,
    } = surface;
    let mut game = UiDriver::headless(
        app,
        Size::new(width as f32 / scale as f32, height as f32 / scale as f32),
    );
    if !args.window_replay {
        replay(&mut game)?;
    }
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    if let Some(quality) = args.quality {
        gpu.set_render_quality(quality);
    }
    if args.cpu_palettes {
        gpu.use_cpu_joint_palettes()?;
    }
    gpu.set_triangle_path(args.triangles.into());
    if args.isolate_opacity {
        gpu.set_opacity_atlas_enabled(false);
    }
    if args.calibrate_triangles && !gpu.set_triangle_calibration(true) {
        return Err(
            "triangle calibration requires auto, GPU timestamps and no concurrent XRG tuning"
                .into(),
        );
    }
    gpu.set_viewport_statistics_enabled(args.profile);
    if let Some(dir) = &args.capture {
        std::fs::create_dir_all(dir)?;
    }
    if args.pass_csv.is_some() && args.queue_depth == 0 {
        return Err("--pass-csv requires a non-zero --queue-depth".into());
    }
    if args.queue_depth != 0 {
        eprintln!(
            "adapter={:?} depth={} scale={}",
            gpu.device.adapter_info(),
            args.queue_depth,
            scale
        );
        throughput(&mut gpu, &mut game, &args, surface)?;
        geometry_stats(&gpu, &args);
        return Ok(());
    }
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Ironwood full frame"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    eprintln!(
        "adapter={:?} size={:?} profile={}",
        gpu.device.adapter_info(),
        target.size(),
        args.profile
    );
    println!(
        "tick,warm,update_ns,record_ns,wait_ns,total_ns,units,enemies,draws,instances,ao,soft,shadow"
    );
    let mut last = 0;
    let start = args.skip;
    let stop = start
        .checked_add(args.warmup)
        .and_then(|n| n.checked_add(args.frames))
        .ok_or("frame range overflow")?;
    for tick in 1..=stop {
        let begin = Instant::now();
        replay_input(&mut game, tick, &args);
        let input_done = Instant::now();
        game.advance_frame(Duration::from_millis(50));
        if tick <= start {
            continue;
        }
        let meshes = gpu.scene_mesh_uploads();
        #[cfg(xrg_frame_bench)]
        gpu.xrg_frame_start(begin);
        let before = gpu.scene_draw_stats();
        let shadow = gpu.scene_shadow_passes();
        let ready = Instant::now();
        let mut draw = || {
            gpu.draw_with_layout(
                game.scene(),
                game.layout(),
                &target,
                scale as f32,
                game.input(),
            )
        };
        let (result, parts) = if args.profile {
            xrack_renderer_wgpu::measure_embedded_frame(draw)
        } else {
            (draw(), [0; 8])
        };
        result?;
        let queued = Instant::now();
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        let end = Instant::now();
        let after = gpu.scene_draw_stats();
        let actors = game.component().get_figures();
        let warm = tick <= start + args.warmup;
        if let Some(trace) = &trace {
            let row = trace.take();
            // The first driver frame arms the fixed clock before its first step.
            if (row.tick == 0 && tick != 1)
                || samples
                    .last()
                    .is_some_and(|(_, prev): &(u32, ironwood_game::BattleSample)| {
                        row.tick != prev.tick + 1
                    })
            {
                return Err(format!("missing or repeated simulation tick at frame {tick}").into());
            }
            samples.push((tick, row));
        }
        println!(
            "{tick},{},{},{},{},{},{},{},{},{},{},{},{}",
            u8::from(warm),
            (ready - begin).as_nanos(),
            (queued - ready).as_nanos(),
            (end - queued).as_nanos(),
            (end - begin).as_nanos(),
            actors.len(),
            actors.iter().filter(|a| a.enemy).count(),
            after.color_draws.saturating_sub(before.color_draws),
            after.color_instances.saturating_sub(before.color_instances),
            after
                .occlusion_evaluations
                .saturating_sub(before.occlusion_evaluations),
            after
                .occlusion_softening_passes
                .saturating_sub(before.occlusion_softening_passes),
            gpu.scene_shadow_passes().saturating_sub(shadow)
        );
        if args.profile {
            let ui = game.component();
            eprintln!(
                "combat,{tick},{},{},{},{}",
                ui.get_effects().len(),
                ui.get_marks().len(),
                ui.get_sparks().len(),
                ui.get_guides().len()
            );
            eprintln!(
                "triangles,{tick},{},{},{},{}",
                after
                    .gpu_triangle_tests
                    .saturating_sub(before.gpu_triangle_tests),
                after
                    .gpu_triangle_reuses
                    .saturating_sub(before.gpu_triangle_reuses),
                after
                    .gpu_triangle_batches
                    .saturating_sub(before.gpu_triangle_batches),
                after
                    .preloaded_meshes
                    .saturating_sub(before.preloaded_meshes)
            );
            let pool = gpu.transient_usage();
            #[cfg(xrg_frame_bench)]
            eprintln!(
                "layout,{tick},{}",
                after.xrg_layout_hits - before.xrg_layout_hits
            );
            #[cfg(xrg_frame_bench)]
            eprintln!(
                "materials,{tick},{}",
                after.xrg_material_reuses - before.xrg_material_reuses
            );
            let atlas = gpu.opacity_atlas_stats();
            eprintln!(
                "sprites,{tick},{},{}",
                atlas.instanced_tiles, atlas.instance_draws
            );
            eprintln!(
                "opacity,{tick},{},{},{}",
                atlas.groups, atlas.submissions, atlas.reused_tiles
            );
            let layers = gpu.opacity_layer_stats();
            eprintln!(
                "hud,{tick},{},{},{}",
                layers.rasterized, layers.reused, layers.direct
            );
            eprintln!(
                "cull,{tick},{},{},{},{},{},{},{},{}",
                after.gpu_frustum_dispatches - before.gpu_frustum_dispatches,
                after.gpu_frustum_candidates - before.gpu_frustum_candidates,
                after.gpu_indirect_draws - before.gpu_indirect_draws,
                after.xrg_run_lengths[0] - before.xrg_run_lengths[0],
                after.xrg_run_lengths[1] - before.xrg_run_lengths[1],
                after.xrg_reused_tables - before.xrg_reused_tables,
                after.xrg_table_bytes - before.xrg_table_bytes,
                after.culled_instances - before.culled_instances
            );
            eprintln!(
                "stage,{tick},{},{},{},{},{},{},{},{},{},{},{}",
                (input_done - begin).as_nanos(),
                (ready - input_done).as_nanos(),
                gpu.scene_mesh_uploads().saturating_sub(meshes),
                after
                    .mesh_vertex_bytes_uploaded
                    .saturating_sub(before.mesh_vertex_bytes_uploaded),
                after
                    .instance_upload_bytes
                    .saturating_sub(before.instance_upload_bytes),
                after
                    .material_mip_levels_uploaded
                    .saturating_sub(before.material_mip_levels_uploaded),
                after
                    .scene_image_uploads
                    .saturating_sub(before.scene_image_uploads),
                after
                    .color_compaction_uploads
                    .saturating_sub(before.color_compaction_uploads),
                after
                    .viewport_cache_allocations
                    .saturating_sub(before.viewport_cache_allocations),
                pool.cached_bytes,
                pool.in_flight_bytes
            );
            eprintln!(
                "cpu,{tick},{},{},{},{},{},{},{},{}",
                parts[0], parts[1], parts[2], parts[3], parts[4], parts[5], parts[6], parts[7]
            );
            gpu.poll_viewport_gpu_timing();
            if let Some(frame) = gpu.viewport_statistics().and_then(|s| s.gpu.as_ref()) {
                if frame.truncated || frame.frame <= last {
                    return Err("misaligned viewport timestamps".into());
                }
                last = frame.frame;
                for v in &frame.views {
                    for p in &v.passes {
                        eprintln!("pass,{tick},{},{},{}", p.name, p.count, p.gpu_nanos);
                    }
                }
            }
        }
        if !warm && let Some(dir) = &args.capture {
            save(
                &gpu,
                &target,
                Some(dir.join(format!("{tick}.rgba"))),
                (tick == stop).then_some(&game),
            )?;
        }
    }
    if let Some(path) = args.battle_csv.as_ref() {
        use std::io::Write;
        let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
        writeln!(
            out,
            "tick,sim_tick,mobile,moved,routes,searches,strikes,damage_events,simulation_ns,actor_ns,routing_ns,search_ns,publish_ns,digest,reused_grids"
        )?;
        for (tick, s) in samples {
            writeln!(
                out,
                "{tick},{},{},{},{},{},{},{},{},{},{},{},{},{:016x},{}",
                s.tick,
                s.mobile,
                s.moved,
                s.routes,
                s.searches,
                s.strikes,
                s.damage_events,
                s.simulation_ns,
                s.actor_ns,
                s.routing_ns,
                s.search_ns,
                s.publish_ns,
                s.digest,
                s.reused_grids
            )?;
        }
        out.flush()?;
    }
    geometry_stats(&gpu, &args);
    Ok(())
}

fn geometry_stats(gpu: &Renderer, args: &Args) {
    if std::env::var("XRACK_GPU_REPORT").as_deref() == Ok("1") {
        eprintln!("XRACK_GPU_REPORT {}", gpu.gpu_report());
    }
    let stats = gpu.scene_draw_stats();
    eprintln!(
        "opaque_pages hits={} candidates={} draws={}",
        stats.opaque_page_hits, stats.opaque_page_candidates, stats.opaque_page_draws
    );
    eprintln!(
        "resident keyframe_bytes={} packet_bytes={} phase_only={} binding_reuses={}",
        stats.motion_keyframe_bytes,
        stats.motion_packet_bytes,
        stats.motion_phase_only,
        stats.motion_binding_reuses
    );
    eprintln!(
        "skeleton dispatches={} palettes={} hits={} bytes={} legacy_uploads={}",
        stats.skeleton_dispatches,
        stats.skeleton_palettes,
        stats.skeleton_hits,
        stats.skeleton_bytes,
        gpu.scene_skin_uploads()
    );
    eprintln!("motion_allocations={}", stats.motion_allocations);
    eprintln!("gpu_markers={}", gpu.gpu_marker_instances());
    eprintln!("direct_underlays={}", stats.direct_underlays);
    eprintln!(
        "motion dispatches={} words={} track_reuses={} opaque_replays={} shaded_candidates={} bundled_draws={}",
        stats.motion_dispatches,
        stats.interpolated_position_words,
        stats.motion_track_reuses,
        stats.viewport_bundle_hits,
        stats.shaded_bundle_candidates,
        stats.bundled_shaded_draws
    );
    let display = gpu.display_batch_stats();
    eprintln!("planned_fills={}", display.planned_fill_instances);
    eprintln!(
        "fill_stacks recorded={} replayed={}",
        display.recorded_fill_stacks, display.replayed_fill_stacks
    );
    let atlas = gpu.opacity_atlas_stats();
    eprintln!(
        "atlas tiles={} instances={} instance_draws={} submissions={}",
        atlas.groups, atlas.instanced_tiles, atlas.instance_draws, atlas.submissions
    );
    if args.profile || std::env::var_os("XRACK_DRAW_TRACE").is_some() {
        #[cfg(not(target_arch = "wasm32"))]
        eprintln!(
            "programs {:?} jobs {:?}",
            gpu.program_cache_stats(),
            gpu.compilation_stats()
        );
        eprintln!(
            "quality={:?} motion_draws={} motion_frames={} scale_samples={} last_gpu_ns={} scale_presentations={} switches={}",
            gpu.render_quality(),
            stats.motion_vector_draws,
            stats.motion_reconstruction_frames,
            stats.scale_samples,
            stats.scale_feedback_ns,
            stats.scale_presentations,
            stats.scale_switches
        );
        eprintln!(
            "cluster_builds={} light_uploads={}",
            stats.cluster_build_dispatches, stats.light_buffer_uploads
        );
        eprintln!(
            "resident_batches={} camera_allocations={} camera_updates={}",
            stats.resident_batch_hits,
            stats.visibility_camera_allocations,
            stats.visibility_camera_updates
        );
        eprintln!(
            "raster={}x{} samples={} tile={} reconstructed={} history={} hdr={} bindings={} frustum={} candidates={}",
            stats.last_raster_size[0],
            stats.last_raster_size[1],
            stats.last_sample_count,
            stats.tile_resolves,
            stats.reconstructed_frames,
            stats.history_frames,
            stats.hdr_resolves,
            stats.gpu_visibility_binding_hits,
            stats.gpu_frustum_dispatches,
            stats.gpu_frustum_candidates
        );
        eprintln!(
            "visibility merged={} shared_depth={} shared_shadow={} pyramids={} hiz_tests={} visible_triangles={}",
            stats.gpu_material_ranges_saved,
            stats.shared_depth_draws,
            stats.shared_shadow_ranges,
            stats.scene_depth_pyramids,
            stats.gpu_triangle_depth_tests,
            stats.gpu_triangle_batches
        );
        eprintln!(
            "replay candidates={} hits={} animated={} draws={} skins={} ao={} shadows={}",
            stats.shaded_bundle_candidates,
            stats.shaded_bundle_hits,
            stats.animated_bundle_hits,
            stats.bundled_shaded_draws,
            gpu.scene_skin_uploads(),
            stats.occlusion_evaluations,
            gpu.scene_shadow_passes()
        );
        eprintln!(
            "draw_stats bundles={} indirect={} tables={} ao_decisions={} ao_medians_ns={:?}",
            stats.viewport_bundle_hits,
            stats.gpu_indirect_draws,
            stats.xrg_reused_tables,
            stats.occlusion_profile_decisions,
            stats.occlusion_profile_ns
        );
    }
    if args.calibrate_triangles || args.profile {
        eprintln!(
            "geometry calibration samples={} decisions={} medians_ns={:?} threshold={} saved_source_bytes={}",
            stats.triangle_profile_samples,
            stats.triangle_profile_decisions,
            stats.triangle_profile_ns,
            stats.triangle_profile_min_blocks,
            stats.gpu_triangle_source_bytes_saved,
        );
    }
}
