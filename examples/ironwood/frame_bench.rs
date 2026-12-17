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
    /// Collect diagnostic per-pass timings in a separate run.
    #[arg(long)]
    profile: bool,
    /// Save every measured frame as unpadded RGBA8, outside the timer.
    #[arg(long)]
    capture: Option<PathBuf>,
    #[arg(long, default_value_t = 101)]
    skip: u32,
    /// Use a bounded ring for throughput. Zero measures serial completion latency.
    #[arg(long, default_value_t=0, value_parser=clap::value_parser!(u8).range(0..=3),conflicts_with="profile")]
    queue_depth: u8,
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
    path: PathBuf,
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
    let data = dst.slice(..).get_mapped_range()?.to_vec();
    std::fs::write(&path, &data)?;
    if let Some(game) = preview {
        xrack_renderer_wgpu::Snapshot {
            width: target.width(),
            height: target.height(),
            rgba: data,
            layout: game.layout().clone(),
        }
        .save_png(path.with_extension("png"))?;
    }
    dst.unmap();
    Ok(())
}

fn throughput(gpu: &mut Renderer, game: &mut Game, args: &Args, scale: u32) -> Result<()> {
    use xrack_renderer_wgpu::OffscreenQueue;
    if args.frames == 0 {
        return Err("at least one frame is required".into());
    }
    let mut ring = OffscreenQueue::new(gpu, [1280 * scale, 720 * scale], args.queue_depth.into())?;
    let first = args.skip.checked_add(args.warmup).ok_or("step overflow")?;
    let stop = first.checked_add(args.frames).ok_or("step overflow")?;
    let mut last = args.skip;
    let mut retire =
        |ring: &mut OffscreenQueue<u32>, game: &Game, renderer: &Renderer| -> Result<()> {
            ring.retire(Duration::from_secs(60), |tick, frame| -> Result<()> {
                if tick != last + 1 {
                    return Err("out-of-order presentation".into());
                }
                last = tick;
                if tick > first
                    && let Some(dir) = &args.capture
                {
                    save(
                        renderer,
                        frame.texture(),
                        dir.join(format!("{tick}.rgba")),
                        (tick == stop).then_some(game),
                    )?;
                }
                Ok(())
            })?
            .ok_or("empty queue")??;
            Ok(())
        };
    let mut begin = None;
    for tick in 1..=stop {
        if tick == first + 1 {
            begin = Some(Instant::now());
        }
        replay_input(game, tick);
        game.advance_frame(Duration::from_millis(50));
        if tick <= args.skip {
            continue;
        }
        if ring.is_full() {
            retire(&mut ring, game, gpu)?;
        }
        ring.submit_with_layout(
            gpu,
            game.scene(),
            game.layout(),
            scale as f32,
            game.input(),
            tick,
        )?;
        if tick == first || tick == stop {
            while !ring.is_empty() {
                retire(&mut ring, game, gpu)?;
            }
        }
    }
    let elapsed = begin.ok_or("empty run")?.elapsed();
    if last != stop {
        return Err("missing frames".into());
    }
    if args.capture.is_none() {
        println!("depth,frames,elapsed_ns,fps");
        println!(
            "{},{},{},{}",
            args.queue_depth,
            args.frames,
            elapsed.as_nanos(),
            f64::from(args.frames) / elapsed.as_secs_f64()
        );
    }
    Ok(())
}
fn replay_input(game: &mut Game, tick: u32) {
    if tick == 134 || tick == 183 {
        game.click("hero-select");
        game.click("hero-select");
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let (app, _session) = ironwood_game::play(args.uhd, None, Some(33471), None)?;
    let mut game = UiDriver::headless(app, Size::new(1280., 720.));
    replay(&mut game)?;
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    gpu.set_triangle_path(args.triangles.into());
    if args.calibrate_triangles && !gpu.set_triangle_calibration(true) {
        return Err(
            "triangle calibration requires auto, GPU timestamps and no concurrent XRG tuning"
                .into(),
        );
    }
    gpu.set_viewport_statistics_enabled(args.profile);
    let scale = if args.uhd { 3 } else { 1 };
    if let Some(dir) = &args.capture {
        std::fs::create_dir_all(dir)?;
    }
    if args.queue_depth != 0 {
        eprintln!(
            "adapter={:?} depth={} scale={}",
            gpu.device.adapter_info(),
            args.queue_depth,
            scale
        );
        throughput(&mut gpu, &mut game, &args, scale)?;
        geometry_stats(&gpu, &args);
        return Ok(());
    }
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Ironwood full frame"),
        size: wgpu::Extent3d {
            width: 1280 * scale,
            height: 720 * scale,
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
        replay_input(&mut game, tick);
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
            #[cfg(xrg_frame_bench)]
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
                dir.join(format!("{tick}.rgba")),
                (tick == stop).then_some(&game),
            )?;
        }
    }
    geometry_stats(&gpu, &args);
    Ok(())
}

fn geometry_stats(gpu: &Renderer, args: &Args) {
    if args.calibrate_triangles || args.profile {
        let stats = gpu.scene_draw_stats();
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
