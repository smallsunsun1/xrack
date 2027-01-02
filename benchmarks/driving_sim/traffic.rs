//! Native 4K traffic workload with an identical interpreted scene.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc,
    time::{Duration, Instant},
};
use xrack_layout::Interaction;
use xrack_renderer_wgpu::{HeadlessRendererStartup, OffscreenQueue, Renderer};
use xrack_runtime::{ItemKind, Node, Value};
fn read_pixels(
    renderer: &Renderer,
    target: &wgpu::Texture,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let bytes = target.width() * 4;
    let stride =
        bytes.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Traffic pixel comparison"),
        size: u64::from(stride) * u64::from(target.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = renderer.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        target.size(),
    );
    renderer.queue.submit([encoder.finish()]);
    let (send, receive) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    receive.recv_timeout(Duration::from_secs(5))??;
    let mapped = buffer.slice(..).get_mapped_range()?;
    Ok(mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| row[..bytes as usize].iter().copied())
        .collect())
}

fn configure_common_lighting(view: &mut Node) {
    // Match the camera projection and GLBs. Use a common lighting profile so
    // renderer-specific fog and shadow filtering do not skew this comparison.
    for name in [
        "shadows",
        "environment",
        "environment-intensity",
        "environment-yaw",
        "scene-tone-map",
        "ambient-color",
        "fog-density",
        "fog-near",
        "fog-far",
    ] {
        view.remove_input(name);
    }
    view.write_input("shadows", false);
    view.write_input("ambient-intensity", 0.0);
    view.write_input("render-mode", "offscreen".to_owned());
}

fn view(mut scene: Node) -> Result<Node, &'static str> {
    let mut view = scene
        .remove_child(0)
        .ok_or("missing traffic scene viewport")?;
    for name in ["x", "y", "clip", "background"] {
        view.remove_input(name);
    }
    configure_common_lighting(&mut view);
    Ok(Node::builder(ItemKind::Window, None).child(view).build())
}
use xrack_runtime::scene3d::{InstancePool3D, InstanceTableRow};
use xrack_runtime::{Point3D, Quaternion3D, Vector3D};

fn pose(slot: usize, offset: f64) -> InstanceTableRow {
    InstanceTableRow {
        position: Point3D::new(
            ((slot % 125) as f64 - 62.) * 3.2 + offset,
            ((slot / 125) as f64 - 3.5) * 2.8,
            0.,
        ),
        orientation: Some(Quaternion3D::from_euler(Vector3D::new(29., -24., 0.))),
        scale: Vector3D::new(0.55, 0.55, 0.55),
        ..Default::default()
    }
}
fn fleet() -> InstancePool3D {
    let mut pool = InstancePool3D::default();
    for slot in 0..1000 {
        assert!(pool.insert(pose(slot, 0.)).is_some());
    }
    pool
}
// Deterministic non-adjacent swaps and pose changes replicated across ten meshes.
fn edit(pool: &mut InstancePool3D, frame: u32) -> Result<(), &'static str> {
    let start = (frame as usize * 337 + 19) % 990;
    let offset = if frame.is_multiple_of(2) { 0.8 } else { -0.8 };
    // The third write repeats the second write from two ticks ago
    // (1 - 2 * 337 = 317 mod 990). A steady stream must skip that no-op.
    for index in [start, start + 1, (start + 317) % 990] {
        let key = pool.handle(index).ok_or("missing vehicle")?;
        if !pool.update(key, pose(index, offset)) {
            return Err("invalid pose");
        }
    }
    let slot = (start + 541) % 990;
    let last = pool.handle(999).ok_or("missing tail")?;
    if !pool.remove(pool.handle(slot).ok_or("missing removal")?)
        || pool.index(last) != Some(slot)
        || pool.insert(pose(999, -offset)).is_none()
    {
        return Err("vehicle swap failed");
    }
    Ok(())
}

enum App {
    Native(traffic_ui::Traffic),
    Dynamic(xrack_interpreter::Instance),
}
impl App {
    fn publish(&mut self, pool: &mut InstancePool3D) -> Result<(), Box<dyn std::error::Error>> {
        self.publish_table(pool.snapshot())
    }
    fn publish_table(
        &mut self,
        table: xrack_runtime::scene3d::InstanceTable3D,
    ) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            Self::Native(app) => app.set_fleet(table),
            Self::Dynamic(app) => app.set("fleet", Value::InstanceTable3D(table))?,
        }
        Ok(())
    }
    fn adaptive(&mut self, enabled: bool) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            App::Native(app) => app.set_adaptive(enabled),
            App::Dynamic(app) => app.set("adaptive", Value::Bool(enabled))?,
        }
        Ok(())
    }
    fn wide(&mut self, enabled: bool) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            App::Native(app) => app.set_wide(enabled),
            App::Dynamic(app) => app.set("wide", Value::Bool(enabled))?,
        }
        Ok(())
    }
    fn textured(&mut self, enabled: bool) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            App::Native(app) => app.set_textured(enabled),
            App::Dynamic(app) => app.set("textured", Value::Bool(enabled))?,
        }
        Ok(())
    }

    fn range(&mut self, first: i64, copies: i64) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            Self::Native(app) => {
                app.set_first(first);
                app.set_copies(copies);
            }
            Self::Dynamic(app) => {
                app.set("first", Value::Int(first))?;
                app.set("copies", Value::Int(copies))?;
            }
        }
        Ok(())
    }
    fn reset(&mut self, covered: bool) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            App::Native(app) => {
                app.set_uhd(true);
                app.set_covered(covered);
                app.invoke_populate();
            }
            App::Dynamic(app) => {
                app.set("uhd", Value::Bool(true))?;
                app.set("covered", Value::Bool(covered))?;
                app.invoke("populate", &[])?;
            }
        }
        Ok(())
    }
    fn scene(&mut self, advance: bool) -> Result<Node, Box<dyn std::error::Error>> {
        Ok(match self {
            App::Native(app) => {
                if advance {
                    app.invoke_advance();
                }
                app.render()
            }
            App::Dynamic(app) => {
                if advance {
                    app.invoke("advance", &[])?;
                }
                app.try_render()?.as_ref().clone()
            }
        })
    }
}
fn highlight(scene: &mut Node, index: usize) {
    let viewport = &mut scene.children_mut()[0];
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = viewport.properties.get("model")
    else {
        panic!("missing model")
    };
    let id = model
        .table_projection()
        .and_then(|layout| layout.runs().nth(index))
        .map(|(_, _, head)| head.id.clone())
        .unwrap_or_default();
    assert!(!id.is_empty());
    viewport.write_input("selected-object", id);
}

fn counts(renderer: &Renderer) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    let buffer = renderer
        .copy_material_commands()
        .ok_or("no GPU material commands")?;
    let (tx, rx) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv_timeout(Duration::from_secs(10))??;
    let data = buffer.slice(..).get_mapped_range()?;
    let mut instances = Vec::new();
    let mut triangles = 0u64;
    for command in data.chunks_exact(20) {
        let elements = u32::from_ne_bytes(command[..4].try_into()?);
        let count = u32::from_ne_bytes(command[4..8].try_into()?);
        triangles += u64::from(count) * u64::from(elements / 3);
        instances.push(count);
    }
    println!(
        "submitted_triangles={triangles} submitted_instances={} counts={instances:?}",
        instances.iter().sum::<u32>()
    );
    Ok(instances)
}

#[derive(clap::Parser)]
struct Options {
    /// Evaluate the MLIR module directly instead of the generated component.
    #[arg(long)]
    interpreter: bool,
    /// Slide the four elevated decks off screen.
    #[arg(long)]
    open: bool,
    /// Use six different base maps per vehicle.
    #[arg(long)]
    textured: bool,
    /// Use ten material slots and two sampler modes on the first fleet.
    #[arg(long)]
    wide: bool,
    /// Swap a non-tail vehicle and issue three pose writes per fleet.
    #[arg(long)]
    churn: bool,
    /// Alternate two independent pools after two seed frames each.
    #[arg(long,conflicts_with_all=["churn","grow","lod"])]
    switch: bool,
    /// Mix auto-simplified vehicle tables with ordinary vehicles and boxes.
    #[arg(long,conflicts_with_all=["churn","grow","textured","wide"])]
    lod: bool,
    /// Begin at 10,000 vehicles and append one row per mesh per frame.
    #[arg(long,conflicts_with_all=["resize","churn"])]
    grow: bool,
    /// Measure isolated publication with prior snapshots still live.
    #[arg(long)]
    snapshot_only: bool,
    /// Include directional shadow fitting and depth draws.
    #[arg(long)]
    shadows: bool,
    /// Fit directional shadow ranges on the GPU instead of the submitting thread.
    #[arg(long, requires = "shadows")]
    gpu_fit: bool,
    /// Select a different vehicle model on every update.
    #[arg(long)]
    select: bool,
    /// Shrink, shift and regrow all ten table windows after a full seed.
    #[arg(long)]
    resize: bool,
    /// Refine visible instances against a current-frame depth pyramid.
    #[arg(long)]
    hiz: bool,
    /// Compare the preceding per-part path with the same scene and GPU.
    #[arg(long)]
    reference: bool,
    /// Collect submitting-thread CPU times separately from the FPS run.
    #[arg(long,conflicts_with_all=["verify","gpu_timeline"])]
    cpu: bool,
    /// Read back the final indirect arguments and twelve frame hashes.
    #[arg(long)]
    verify: bool,
    /// Rotate mixed LOD, shadows and early depth, trim, then redraw at 960x540.
    #[arg(long,requires="lod",value_parser=clap::value_parser!(u32).range(1..=10000),conflicts_with_all=["verify","reference","gpu_timeline","cpu","snapshot_only","resize","shadows","hiz","select","open"])]
    soak_cycles: Option<u32>,
    /// Write raw 3840x2160 images while verifying.
    #[arg(long, requires = "verify")]
    dump_dir: Option<std::path::PathBuf>,
    /// Write a CSV of GPU timestamps from a separate profiling run.
    #[arg(long, conflicts_with = "verify")]
    gpu_timeline: Option<std::path::PathBuf>,
}

fn interpreted() -> Result<App, Box<dyn std::error::Error>> {
    let file = runfiles::Runfiles::create()?
        .rlocation(env!("XR_TRAFFIC_SCENE"))
        .ok_or("traffic scene missing")?;
    let mut module = xrack_compiler::prepare_preview(
        &std::fs::read_to_string(&file)?,
        file.to_str().ok_or("invalid filename")?,
        Default::default(),
    )?;
    let catalog = module.take_translation_catalog();
    let (program, _) = xrack_interpreter::Program::from_module_with_file_resources(
        &module.module,
        &file,
        catalog,
    )?;
    Ok(App::Dynamic(program.create("Traffic")?))
}
fn mixed_view(app: &mut App, phase: u32) -> Result<Node, Box<dyn std::error::Error>> {
    let mut scene = view(app.scene(true)?)?;
    let viewport = &mut scene.children_mut()[0];
    viewport.write_input("width", xrack_runtime::Length(960.));
    viewport.write_input("height", xrack_runtime::Length(540.));
    viewport.write_input("shadows", phase != 0);
    viewport.write_input("shadow-map-size", 256_i64);
    viewport.write_input("depth-prepass", phase == 2);
    viewport.write_input("ambient-occlusion", phase == 2);
    Ok(scene)
}

fn soak(
    app: &mut App,
    renderer: &mut Renderer,
    cycles: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let input = Interaction::default();
    let mut hash = DefaultHasher::new();
    let initial = renderer.scene_draw_stats();
    let mut peak = 0;
    for cycle in 0..cycles {
        renderer.set_gpu_shadow_fitting(cycle % 2 != 0);
        for phase in 0..4 {
            let scene = mixed_view(app, phase)?;
            let image = renderer.snapshot(&scene, 960, 540, 1., &input)?.rgba;
            image.hash(&mut hash);
            let stats = renderer.scene_draw_stats();
            peak = peak.max(stats.shadow_atlas_bytes + stats.resident_table_gpu_bytes);
            if phase == 3 {
                if stats.shadow_atlas_bytes == 0 {
                    return Err("shadow atlas missing".into());
                }
                renderer.trim_render_caches();
                let cleared = renderer.scene_draw_stats();
                if cleared.resident_table_slots != 0
                    || cleared.resident_table_cpu_bytes != 0
                    || cleared.resident_table_gpu_bytes != 0
                    || cleared.shadow_atlas_bytes != 0
                {
                    return Err(format!("retained scene resources after cycle {cycle}").into());
                }
                #[cfg(test)]
                {
                    let report = renderer.gpu_report();
                    for item in ["ray_history", "ray_queues"] {
                        assert_eq!(
                            report["memory"][item].as_u64(),
                            Some(0),
                            "retained {item} after trim cycle {cycle}"
                        );
                    }
                }
                let passes = renderer.scene_shadow_passes();
                let restored = renderer.snapshot(&scene, 960, 540, 1., &input)?.rgba;
                if image != restored || renderer.scene_shadow_passes() <= passes {
                    let changed = image.iter().zip(&restored).filter(|(a, b)| a != b).count();
                    let next = renderer.scene_shadow_passes();
                    return Err(format!("failed to reconstruct shadows at cycle {cycle}, passes {passes} to {next}, changed channels {changed}").into());
                }
                renderer.trim_render_caches();
            }
        }
    }
    let stats = renderer.scene_draw_stats();
    println!(
        "cycles={cycles} snapshots={} restores={cycles} resident={} gpu_fits={} peak_tracked_bytes={peak} hash={:016x}",
        u64::from(cycles) * 5,
        stats.resident_table_views - initial.resident_table_views,
        stats.resident_shadow_fits - initial.resident_shadow_fits,
        hash.finish()
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use clap::Parser;
    let options = Options::parse();
    if options.snapshot_only {
        let mut pool = fleet();
        let mut history = [pool.snapshot(), pool.snapshot()];
        for _ in 0..2 {
            let mut times = Vec::with_capacity(20000);
            for i in 0..20000 {
                edit(&mut pool, i)?;
                let start = Instant::now();
                let snapshot = std::hint::black_box(pool.snapshot());
                times.push(start.elapsed().as_nanos());
                history[i as usize % 2] = snapshot;
            }
            times.sort_unstable();
            println!(
                "publish_ns={} publish_p95_ns={}",
                times[10000], times[19000]
            );
        }
        std::hint::black_box(history);
        return Ok(());
    }
    if let Some(path) = &options.dump_dir {
        std::fs::create_dir_all(path)?;
    }
    let mut app = if options.interpreter {
        interpreted()?
    } else {
        App::Native(traffic_ui::Traffic::new())
    };
    app.textured(options.textured || options.wide)?;
    app.wide(options.wide)?;
    app.adaptive(options.lod)?;
    app.reset(!options.open)?;
    let mut chunks = options.switch.then(|| [fleet(), fleet()]);
    let mut pool = options.churn.then(fleet);
    if let Some(pool) = &mut pool {
        app.publish(pool)?;
    }
    let (mut renderer, _device) = HeadlessRendererStartup::start().finish(&app.scene(false)?)?;
    if let Some(cycles) = options.soak_cycles {
        return soak(&mut app, &mut renderer, cycles);
    }
    renderer.set_gpu_shadow_fitting(options.gpu_fit);
    if options.reference {
        renderer.use_reference_batches()?;
    }
    let mut queue = OffscreenQueue::new(&renderer, [3840, 2160], 2)?;
    let input = Interaction::default();
    let verify = options.verify;
    let capture = options
        .gpu_timeline
        .as_ref()
        .map(|_| xrack_renderer_wgpu::GpuPassCapture::default());
    if capture.is_some()
        && !renderer
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
    {
        return Err("GPU timestamps are unavailable on this adapter".into());
    }
    let n = if verify { 12u32 } else { 80 };
    for warm in [true, false] {
        if options.grow {
            pool = Some(fleet());
            app.range(0, 2000)?;
        }
        let mut cpu = Vec::new();
        let mut scene_cpu = Vec::new();
        let mut hashes = Vec::new();
        let mut expanded = 0;
        let mut times = Vec::new();
        let baseline = renderer.scene_draw_stats();
        let start = Instant::now();
        for i in 0..n + 2 {
            let scene = if i < n {
                let a = Instant::now();
                if let Some(chunks) = &mut chunks {
                    let tick = i + if warm { 0 } else { n };
                    let slot = (tick as usize / 2) % 2;
                    let pool = &mut chunks[slot];
                    edit(pool, tick)?;
                    app.publish(pool)?;
                }
                if let Some(pool) = &mut pool {
                    if options.grow {
                        if i != 0 {
                            pool.insert(pose(1000 + i as usize - 1, 0.))
                                .ok_or("failed to append vehicle")?;
                        }
                    } else {
                        edit(pool, i + if warm { 0 } else { n })?;
                    }
                    app.publish(pool)?;
                }
                if options.resize {
                    let (first, copies) =
                        [(0, 1000), (0, 999), (7, 985), (0, 900), (15, 985), (0, 999)]
                            [i as usize % 6];
                    app.range(first, copies)?;
                }
                let mut scene = view(app.scene(true)?)?;
                if options.select {
                    highlight(&mut scene, i as usize % 10);
                }
                if options.shadows {
                    scene.children_mut()[0].write_input("shadows", true);
                    scene.children_mut()[0].write_input("shadow-map-size", 512_i64);
                }
                if options.hiz {
                    scene.children_mut()[0].write_input("depth-prepass", true);
                }
                times.push(a.elapsed().as_nanos());
                Some(scene)
            } else {
                None
            };
            if queue.is_full() || (scene.is_none() && !queue.is_empty()) {
                queue
                    .retire(Duration::from_secs(60), |index, frame| {
                        if verify && !warm {
                            let mut h = DefaultHasher::new();
                            let pixels = read_pixels(&renderer, frame.texture())?;
                            if let Some(out) = &options.dump_dir {
                                std::fs::write(out.join(format!("{index}.rgba")), &pixels)?;
                            }
                            pixels.hash(&mut h);
                            hashes.push((index, h.finish()));
                        }
                        Ok::<_, Box<dyn std::error::Error>>(())
                    })?
                    .ok_or("no frame")??;
            }
            if let Some(scene) = scene {
                if !warm && let Some(capture) = &capture {
                    renderer.poll_viewport_gpu_timing();
                    capture.sample(&mut renderer, u64::from(i) + 1, 1);
                }
                if options.cpu && !warm {
                    let (result, sample) = xrack_renderer_wgpu::measure_encoding(|| {
                        queue.submit(&mut renderer, &scene, 2., &input, i)
                    });
                    result?;
                    let phases = sample.thread_ns.ok_or("no submitting thread CPU clock")?;
                    cpu.push(phases.iter().sum::<u64>());
                    scene_cpu.push(phases[2]);
                } else {
                    queue.submit(&mut renderer, &scene, 2., &input, i)?;
                }
                if let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                    scene.children[0].properties.get("model")
                {
                    expanded += u32::from(model.geometry_materialized());
                }
            }
        }
        let dt = start.elapsed();
        let stats = renderer.scene_draw_stats();
        assert!(queue.is_empty());
        assert_eq!(stats.last_raster_size, [3840, 2160]);
        assert_eq!(stats.last_sample_count, 4);
        if !warm {
            if verify
                && (stats.gpu_material_commands > baseline.gpu_material_commands
                    || stats.gpu_lod_batches > baseline.gpu_lod_batches)
            {
                counts(&renderer)?;
            }
            if let (Some(capture), Some(path)) = (&capture, &options.gpu_timeline) {
                renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
                renderer.poll_viewport_gpu_timing();
                let mut csv = Vec::new();
                capture.write_timeline(&mut csv)?;
                if csv.iter().filter(|&&b| b == b'\n').count() <= 1 {
                    return Err("renderer recorded no GPU passes".into());
                }
                std::fs::write(path, csv)?;
            }
            println!(
                "lod_plan_hits={} deferred={} lod_bins={} slots={} table_views={} table_runs={} table_rows={} expanded_frames={}",
                stats.resident_lod_plan_hits - baseline.resident_lod_plan_hits,
                stats.deferred_visibility_views - baseline.deferred_visibility_views,
                stats.gpu_lod_batches - baseline.gpu_lod_batches,
                renderer
                    .device
                    .limits()
                    .max_binding_array_sampler_elements_per_shader_stage,
                stats.resident_table_views - baseline.resident_table_views,
                stats.resident_table_runs - baseline.resident_table_runs,
                stats.resident_table_rows - baseline.resident_table_rows,
                expanded,
            );
            println!(
                "selected_views={} inactive={} shared_views={} seeds={} evictions={}",
                stats.resident_selected_views - baseline.resident_selected_views,
                stats.resident_inactive_rows - baseline.resident_inactive_rows,
                stats.resident_shared_views - baseline.resident_shared_views,
                stats.resident_table_seeds - baseline.resident_table_seeds,
                stats.resident_table_evictions - baseline.resident_table_evictions,
            );
            println!(
                "layouts={} cpu_row_bytes={} gpu_row_bytes={} patch_rows={} patch_ranges={} growths={} migrated={} gpu_fits={}",
                stats.resident_table_slots,
                stats.resident_table_cpu_bytes,
                stats.resident_table_gpu_bytes,
                stats.resident_patch_rows - baseline.resident_patch_rows,
                stats.resident_patch_ranges - baseline.resident_patch_ranges,
                stats.resident_growths - baseline.resident_growths,
                stats.resident_migrated_bytes - baseline.resident_migrated_bytes,
                stats.resident_shadow_fits - baseline.resident_shadow_fits
            );
            println!(
                "palette={} palette_uploads={} mdi={} grouped={}",
                stats.material_palette_binds - baseline.material_palette_binds,
                stats.material_palette_uploads - baseline.material_palette_uploads,
                stats.multi_draw_calls - baseline.multi_draw_calls,
                stats.multi_draw_commands - baseline.multi_draw_commands
            );
            println!(
                "resident={} local_bytes={} pose_bytes={} pose_reuses={}",
                stats.gpu_parent_instances - baseline.gpu_parent_instances,
                stats.gpu_local_transform_bytes - baseline.gpu_local_transform_bytes,
                stats.gpu_parent_bytes - baseline.gpu_parent_bytes,
                stats.resident_pose_reuses - baseline.resident_pose_reuses
            );
            println!(
                "hiz={}",
                stats.instance_hiz_views - baseline.instance_hiz_views
            );
            if !cpu.is_empty() {
                cpu.sort_unstable();
                scene_cpu.sort_unstable();
                println!(
                    "submit_cpu_ns={} submit_p95_ns={} scene_cpu_ns={}",
                    cpu[cpu.len() / 2],
                    cpu[cpu.len() * 95 / 100],
                    scene_cpu[scene_cpu.len() / 2]
                );
            }
            println!(
                "texture_tables={} texture_uploads={}",
                stats.texture_palette_binds - baseline.texture_palette_binds,
                stats.texture_palette_uploads - baseline.texture_palette_uploads
            );
            times.sort_unstable();
            println!(
                "parts={} pairs={} screens={} blockers={}",
                stats.gpu_material_commands - baseline.gpu_material_commands,
                stats.gpu_material_candidates - baseline.gpu_material_candidates,
                stats.gpu_occlusion_views - baseline.gpu_occlusion_views,
                stats.gpu_occluders - baseline.gpu_occluders
            );
            println!(
                "batches={} candidates={} indirect={} color_draws={}",
                stats.gpu_frustum_batches - baseline.gpu_frustum_batches,
                stats.gpu_frustum_candidates - baseline.gpu_frustum_candidates,
                stats.gpu_indirect_draws - baseline.gpu_indirect_draws,
                stats.color_draws - baseline.color_draws
            );
            println!(
                "fps={:.2} prepare_ns={} bytes={} frames={} hashes={:?}",
                n as f64 / dt.as_secs_f64(),
                times[n as usize / 2],
                (stats.instance_upload_bytes - baseline.instance_upload_bytes) / n as u64,
                stats.viewport_renders - baseline.viewport_renders,
                hashes
            );
        }
    }
    Ok(())
}

#[test]
fn traffic_material_counts_and_pixels_match_both_backends() -> Result<(), Box<dyn std::error::Error>>
{
    let mut native = App::Native(traffic_ui::Traffic::new());
    let mut dynamic = interpreted()?;
    native.reset(true)?;
    dynamic.reset(true)?;
    let (renderer, device) = HeadlessRendererStartup::start().finish(&native.scene(false)?)?;
    // Identical back-to-back scenes can reuse a retained viewport. Separate
    // renderers force both execution paths to produce their own GPU commands.
    let mut renderers = [renderer, Renderer::with_device(device.clone())?];
    let mut references = [
        Renderer::with_device(device.clone())?,
        Renderer::with_device(device)?,
    ];
    let input = Interaction::default();
    for (step, (covered, hiz)) in [
        (true, false),
        (false, false),
        (true, false),
        (true, true),
        (false, true),
        (true, true),
    ]
    .into_iter()
    .enumerate()
    {
        let mut prior = None;
        for ((app, renderer), reference) in [&mut native, &mut dynamic]
            .into_iter()
            .zip(&mut renderers)
            .zip(&mut references)
        {
            match app {
                App::Native(component) => component.set_covered(covered),
                App::Dynamic(component) => component.set("covered", Value::Bool(covered))?,
            }
            let mut scene = view(app.scene(true)?)?;
            if hiz {
                scene.children_mut()[0].write_input("depth-prepass", true);
            }
            let before = renderer.scene_draw_stats();
            let actual = renderer.snapshot(&scene, 3840, 2160, 2., &input)?;
            let after = renderer.scene_draw_stats();
            if renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                assert_eq!(
                    after.instance_hiz_views - before.instance_hiz_views,
                    u64::from(hiz)
                );
                if renderer
                    .device
                    .features()
                    .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
                {
                    assert_eq!(after.multi_draw_calls - before.multi_draw_calls, 10);
                    assert_eq!(after.multi_draw_commands - before.multi_draw_commands, 60);
                    assert_eq!(
                        after.material_palette_binds - before.material_palette_binds,
                        10
                    );
                    if step >= 1 {
                        assert_eq!(
                            after.material_palette_uploads,
                            before.material_palette_uploads
                        );
                    }
                }
                if step >= 3 {
                    assert!(after.gpu_parent_instances > before.gpu_parent_instances);
                    assert_eq!(
                        after.gpu_local_transform_bytes,
                        before.gpu_local_transform_bytes
                    );
                    assert!(after.instance_upload_bytes - before.instance_upload_bytes <= 896);
                }
            }
            let rows = counts(renderer)?;
            assert_eq!(rows.len(), 61);
            if covered {
                // The first ten draws have six independently culled parts each.
                assert!(
                    rows[..60]
                        .chunks_exact(6)
                        .any(|p| p.iter().any(|n| *n != p[0]))
                );
                assert!(rows[..60].iter().sum::<u32>() < 50_000);
                assert_eq!(rows[60], 4);
            } else {
                assert_eq!(&rows[..60], &[1000; 60]);
                assert_eq!(rows[60], 0);
            }
            scene.children_mut()[0].write_input("frustum-culling", false);
            let expected = reference.snapshot(&scene, 3840, 2160, 2., &input)?;
            assert!(
                actual.rgba == expected.rgba,
                "lost visible pixels, covered={covered}"
            );
            if let Some((previous, counts)) = prior.take() {
                assert!(actual.rgba == previous);
                assert_eq!(rows, counts);
            }
            prior = Some((actual.rgba, rows));
        }
    }
    Ok(())
}

#[test]
fn indexed_base_maps_match_individual_material_bindings() -> Result<(), Box<dyn std::error::Error>>
{
    let mut native = App::Native(traffic_ui::Traffic::new());
    let mut dynamic = interpreted()?;
    for app in [&mut native, &mut dynamic] {
        app.textured(true)?;
        app.reset(true)?;
    }
    let (mut aot, device) = HeadlessRendererStartup::start().finish(&native.scene(false)?)?;
    let mut interpreter = Renderer::with_device(device.clone())?;
    let mut reference = Renderer::with_device(device)?;
    reference.use_reference_batches()?;
    let input = Interaction::default();
    // Switching to a different slot layout must invalidate the retained
    // packet, including when the original mesh becomes active again.
    for (step, wide) in [false, false, false, true, true, true, false, false]
        .into_iter()
        .enumerate()
    {
        native.wide(wide)?;
        dynamic.wide(wide)?;
        let scene = view(native.scene(true)?)?;
        let runtime = view(dynamic.scene(true)?)?;
        let mut expected_pixels = None;
        for (renderer, frame) in [(&mut aot, &scene), (&mut interpreter, &runtime)] {
            let before = renderer.scene_draw_stats();
            let actual = renderer.snapshot(frame, 3840, 2160, 2., &input)?;
            let after = renderer.scene_draw_stats();
            let steady = !matches!(step, 0 | 3);
            if renderer.device.adapter_info().backend == wgpu::Backend::Metal
                && renderer.device.features().contains(wgpu::Features::INDIRECT_FIRST_INSTANCE
                    | wgpu::Features::TEXTURE_BINDING_ARRAY
                    | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING)
                && renderer.device.limits().max_binding_array_elements_per_shader_stage >= 20
                && renderer.device.limits().max_binding_array_sampler_elements_per_shader_stage >= 10
            {
                assert_eq!(after.texture_palette_binds - before.texture_palette_binds, 10);
                assert_eq!(after.multi_draw_commands - before.multi_draw_commands, if wide {64} else {60});
                if steady {
                    assert_eq!(after.texture_palette_uploads, before.texture_palette_uploads);
                    assert_eq!(after.resident_table_views - before.resident_table_views, 1);
                    assert_eq!(after.resident_table_rows - before.resident_table_rows, 10_004);
                    assert_eq!(after.resident_table_runs - before.resident_table_runs, 14);
                    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = frame.children[0].properties.get("model") else {
                        panic!("missing scene model");
                    };
                    assert!(!model.geometry_materialized(), "expanded the final geometry at step {step}");
                } else {
                    assert_eq!(after.resident_table_views, before.resident_table_views);
                }
            }
            if expected_pixels.is_none() {
                expected_pixels = Some(reference.snapshot(&scene, 3840, 2160, 2., &input)?.rgba);
            }
            assert!(
                expected_pixels.as_ref() == Some(&actual.rgba),
                "texture slot mismatch at step {step}"
            );
        }
    }
    Ok(())
}

#[test]
fn resident_poses_match_live_depth_ao_and_casters() -> Result<(), Box<dyn std::error::Error>> {
    let mut aot = App::Native(traffic_ui::Traffic::new());
    let mut dynamic = interpreted()?;
    aot.reset(true)?;
    dynamic.reset(true)?;
    let (main, device) = HeadlessRendererStartup::start().finish(&aot.scene(false)?)?;
    let mut drawers = [main, Renderer::with_device(device.clone())?];
    let mut full = Renderer::with_device(device)?;
    full.use_reference_batches()?;
    for (step, (depth, ao, shadow)) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (true, true, true),
        (true, false, false),
    ]
    .into_iter()
    .enumerate()
    {
        let mut reference = None;
        for (app, renderer) in [&mut aot, &mut dynamic].into_iter().zip(&mut drawers) {
            let mut scene = view(app.scene(true)?)?;
            let v = &mut scene.children_mut()[0];
            for (k, val) in [
                ("depth-prepass", depth),
                ("ambient-occlusion", ao),
                ("shadows", shadow),
            ] {
                v.write_input(k, val);
            }
            v.write_input("shadow-map-size", 256_i64);
            v.write_input("ambient-intensity", 0.4);
            v.write_input("width", xrack_runtime::Length(640.));
            v.write_input("height", xrack_runtime::Length(360.));
            let before = renderer.scene_draw_stats();
            let shadows_before = renderer.scene_shadow_passes();
            let actual = renderer
                .snapshot(&scene, 640, 360, 1., &Interaction::default())?
                .rgba;
            let after = renderer.scene_draw_stats();
            if shadow {
                assert!(
                    renderer.scene_shadow_passes() > shadows_before,
                    "shadow pass at step {step}"
                );
            }
            if ao {
                assert!(
                    after.occlusion_pixels > before.occlusion_pixels,
                    "AO pass at step {step}"
                );
            }
            if step >= 2 && renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                assert_eq!(
                    after.resident_table_views - before.resident_table_views,
                    1,
                    "step {step}"
                );
                assert_eq!(
                    after.gpu_local_transform_bytes,
                    before.gpu_local_transform_bytes
                );
            }
            if reference.is_none() {
                reference = Some(
                    full.snapshot(&scene, 640, 360, 1., &Interaction::default())?
                        .rgba,
                );
            }
            assert!(
                reference.as_ref() == Some(&actual),
                "pose or pass visibility mismatch at step {step}"
            );
        }
    }
    Ok(())
}

#[test]
fn resident_selection_and_windows_keep_logical_identity() -> Result<(), Box<dyn std::error::Error>>
{
    let mut aot = App::Native(traffic_ui::Traffic::new());
    let mut dynamic = interpreted()?;
    aot.reset(true)?;
    dynamic.reset(true)?;
    let (main, device) = HeadlessRendererStartup::start().finish(&aot.scene(false)?)?;
    let mut renderers = [main, Renderer::with_device(device.clone())?];
    let mut reference = Renderer::with_device(device.clone())?;
    reference.use_reference_batches()?;
    // Inline Scene3D.prepare literals intentionally omit temporary row keys.
    // Mount a keyed marker so selection by persistent reference is exercised
    // alongside selection by authored ID, even when table sizes change.
    let marker =
        xrack_runtime::scene3d::model_nodes(&xrack_runtime::VecModel::from(vec![()]), |()| {
            xrack_runtime::scene3d::SceneNodeDefinition {
                id: "marker".into(),
                instancing_lod_range: [0., -1.],
                instancing_lod_factor: -1.,
                instance_count_override: -1,
                receives_shadow: true,
                casts_shadow: true,
                mesh: "primitive:box",
                position: [0., 0., 12.],
                color: xrack_runtime::Color(0xf78420ff),
                scale: [18., 18., 1.],
                visible: true,
                opacity: 1.,
                layers: xrack_runtime::scene3d::MAIN_LAYER,
                ..Default::default()
            }
            .prepare(|_| None, true)
        });
    let scenes = xrack_runtime::scene3d::SceneProjectionCache::new();
    let mut control = Renderer::with_device(device)?;
    control.use_reference_batches()?;
    let input = Interaction::default();
    for (step, (first, copies)) in [
        (0, 1000),
        (0, 999),
        (3, 997),
        (8, 971),
        (0, 1000),
        (0, 1000),
        (0, 999),
    ]
    .into_iter()
    .enumerate()
    {
        let mut prior = None;
        for (app, renderer) in [&mut aot, &mut dynamic].into_iter().zip(&mut renderers) {
            app.range(first, copies)?;
            let mut scene = view(app.scene(true)?)?;
            let viewport = &mut scene.children_mut()[0];
            viewport.write_input("width", xrack_runtime::Length(960.));
            viewport.write_input("height", xrack_runtime::Length(540.));
            let Some(Value::SceneObjects(model)) = viewport
                .properties
                .get("model")
                .and_then(xrack_runtime::PropertyRef::to_value)
            else {
                panic!("missing model")
            };
            let model = scenes.combine_scenes(&model, &marker);
            viewport.write_input(
                "model",
                xrack_runtime::PropertyValue::SceneObjects(model.clone()),
            );
            let unselected = scene.clone();
            if step == 2 || step == 4 {
                let reference = marker.node_reference(0);
                assert!(!reference.is_empty());
                scene.children_mut()[0].write_input("selected-nodes", vec![reference]);
            } else if step != 5 {
                highlight(&mut scene, step);
            }
            let before = renderer.scene_draw_stats();
            let pixels = renderer.snapshot(&scene, 960, 540, 1., &input)?.rgba;
            let after = renderer.scene_draw_stats();
            if step > 0 && renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                assert_eq!(
                    after.resident_table_views - before.resident_table_views,
                    1,
                    "step {step}"
                );
                assert_eq!(
                    after.resident_selected_views - before.resident_selected_views,
                    u64::from(step != 5)
                );
                assert_eq!(
                    after.resident_inactive_rows - before.resident_inactive_rows,
                    10 * (1000 - copies as u64)
                );
                assert!(
                    !model.geometry_materialized(),
                    "step {step} forced CPU expansion"
                );
                if step >= 2 {
                    assert_eq!(
                        after.gpu_local_transform_bytes,
                        before.gpu_local_transform_bytes
                    );
                }
            }
            let rows = counts(renderer).map_err(|e| {
                format!(
                    "{e} at step {step} seeds={} views={} culled={}",
                    after.resident_table_seeds,
                    after.resident_table_views,
                    after.distance_filtered_instances
                )
            })?;
            if let Some((image, expected_rows)) = &prior {
                assert!(&pixels == image, "backend disagreement at step {step}");
                assert_eq!(&rows, expected_rows);
            } else {
                let expected = reference.snapshot(&scene, 960, 540, 1., &input)?.rgba;
                assert!(
                    pixels == expected,
                    "selection or window mismatch at step {step}"
                );
                assert_eq!(rows, counts(&reference)?);
            }
            if step != 5 {
                let base = control.snapshot(&unselected, 960, 540, 1., &input)?.rgba;
                assert!(
                    pixels != base,
                    "selection did not change the image at step {step}"
                );
            }
            assert_eq!(model.objects().len(), copies as usize * 10 + 5);
            assert_eq!(
                model.objects()[0].instance_order().unwrap().ordinal,
                first as u32
            );
            if step == 6 {
                if renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                    assert!(
                        after.resident_table_gpu_bytes > 0 && after.resident_table_cpu_bytes > 0
                    );
                }
                renderer.trim_render_caches();
                let trimmed = renderer.scene_draw_stats();
                assert_eq!(
                    (
                        trimmed.resident_table_slots,
                        trimmed.resident_table_cpu_bytes,
                        trimmed.resident_table_gpu_bytes
                    ),
                    (0, 0, 0)
                );
                let fresh = renderer.snapshot(&scene, 960, 540, 1., &input)?.rgba;
                assert!(fresh == pixels);
            }
            prior = Some((pixels, rows));
        }
    }
    Ok(())
}

#[test]
fn resident_views_share_only_matching_poses() -> Result<(), Box<dyn std::error::Error>> {
    let mut aot = App::Native(traffic_ui::Traffic::new());
    let mut dynamic = interpreted()?;
    for app in [&mut aot, &mut dynamic] {
        app.reset(true)?;
        let (mut renderer, device) = HeadlessRendererStartup::start().finish(&app.scene(false)?)?;
        let mut reference = Renderer::with_device(device)?;
        reference.use_reference_batches()?;
        let input = Interaction::default();
        for (step, distinct) in [false, false, true, true, false, true]
            .into_iter()
            .enumerate()
        {
            let mut scene = view(app.scene(true)?)?;
            let viewport = &mut scene.children_mut()[0];
            viewport.write_input("width", xrack_runtime::Length(640.));
            viewport.write_input("height", xrack_runtime::Length(360.));
            let mut right = viewport.clone();
            right.write_input("x", xrack_runtime::Length(640.));
            // Also change the second frustum while sharing the first
            // viewport's pose. The output buffers must stay view-local.
            let orbit = step >= 4;
            if orbit {
                right.write_input("camera", String::new());
                right.write_input("camera-orthographic-height", 164.);
                right.write_input("camera-distance", 450.);
                right.write_input("camera-yaw", 17.);
            }
            scene.push_child(right);
            if distinct {
                let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                    scene.children[1].properties.get("model")
                else {
                    panic!("missing model")
                };
                let id = model
                    .table_projection()
                    .unwrap()
                    .runs()
                    .next()
                    .unwrap()
                    .2
                    .id
                    .clone();
                scene.children_mut()[1].write_input("selected-object", id);
            }
            let before = renderer.scene_draw_stats();
            let image = renderer.snapshot(&scene, 1280, 360, 1., &input)?.rgba;
            let after = renderer.scene_draw_stats();
            let expected = reference.snapshot(&scene, 1280, 360, 1., &input)?.rgba;
            assert!(image == expected, "overwritten viewport at step {step}");
            let differs = image
                .chunks_exact(1280 * 4)
                .any(|row| row[..640 * 4] != row[640 * 4..]);
            assert_eq!(
                differs,
                distinct || orbit,
                "expected two independent views at step {step}"
            );
            if step >= 1
                && step != 2
                && renderer.device.adapter_info().backend == wgpu::Backend::Metal
            {
                assert_eq!(
                    after.resident_table_views - before.resident_table_views,
                    2,
                    "step {step}"
                );
                assert_eq!(
                    after.resident_shared_views - before.resident_shared_views,
                    u64::from(!distinct),
                    "step {step}"
                );
                assert_eq!(
                    after.gpu_parent_dispatches - before.gpu_parent_dispatches,
                    if distinct { 2 } else { 1 }
                );
            }
        }
    }
    Ok(())
}

#[test]
fn pool_edits_shadows_and_budget_match_fresh_geometry() -> Result<(), Box<dyn std::error::Error>> {
    let mut aot = App::Native(traffic_ui::Traffic::new());
    let mut dynamic = interpreted()?;
    aot.reset(false)?;
    dynamic.reset(false)?;
    let (first, device) = HeadlessRendererStartup::start().finish(&aot.scene(false)?)?;
    let mut drawers = [first, Renderer::with_device(device.clone())?];
    let mut full = Renderer::with_device(device)?;
    full.use_reference_batches()?;
    let mut pool = fleet();
    let mut missing = None;
    let input = Interaction::default();
    for step in 0..11 {
        match step {
            0 => {}
            4 => {
                let key = pool.handle(135).unwrap();
                assert!(pool.remove(key));
                missing = Some(key);
            }
            5 => {
                assert!(pool.insert(pose(999, 1.)).is_some());
                assert_eq!(pool.index(missing.unwrap()), None);
            }
            6 => {
                // Skip a published version. A patch alone would miss its edits.
                edit(&mut pool, 99)?;
                let _ = pool.snapshot();
                edit(&mut pool, step)?;
            }
            _ => edit(&mut pool, step)?,
        }
        let mut reference = None;
        for (app, renderer) in [&mut aot, &mut dynamic].into_iter().zip(&mut drawers) {
            app.publish(&mut pool)?;
            let shadow = (3..=7).contains(&step);
            let (start, count) = if step == 3 { (10, 960) } else { (0, 1000) };
            app.range(start, count)?;
            let mut scene = view(app.scene(true)?)?;
            if step == 2 || step == 7 {
                highlight(&mut scene, 1);
            }
            let viewport = &mut scene.children_mut()[0];
            viewport.write_input("width", xrack_runtime::Length(640.));
            viewport.write_input("height", xrack_runtime::Length(360.));
            viewport.write_input("shadows", shadow);
            viewport.write_input("shadow-map-size", 256_i64);
            let before = renderer.scene_draw_stats();
            let image = renderer.snapshot(&scene, 640, 360, 1., &input)?.rgba;
            let after = renderer.scene_draw_stats();
            let metal = renderer.device.adapter_info().backend == wgpu::Backend::Metal;
            if metal && (1..=7).contains(&step) {
                let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                    scene.children[0].properties.get("model")
                else {
                    panic!()
                };
                assert!(!model.geometry_materialized(), "expanded at {step}");
                assert_eq!(
                    after.resident_table_views - before.resident_table_views,
                    1,
                    "step {step}"
                );
                if (2..=5).contains(&step) || step == 7 {
                    let (rows, ranges) = match step {
                        3 => (4, 3), // redundant write
                        4 | 5 => (1, 1),
                        _ => (5, 4),
                    };
                    assert_eq!(
                        after.resident_patch_rows - before.resident_patch_rows,
                        rows,
                        "step {step}"
                    );
                    assert_eq!(
                        after.gpu_local_transform_bytes - before.gpu_local_transform_bytes,
                        rows * 48
                    );
                    assert_eq!(
                        after.resident_patch_ranges - before.resident_patch_ranges,
                        ranges
                    );
                }
                if step == 6 {
                    assert!(
                        after.gpu_local_transform_bytes - before.gpu_local_transform_bytes >= 48000
                    );
                }
            }
            let expected = if let Some(pixels) = &reference {
                pixels
            } else {
                reference.insert(full.snapshot(&scene, 640, 360, 1., &input)?.rgba)
            };
            assert!(&image == expected, "pool mismatch at {step}");
            if step == 7 {
                renderer.set_scene_instance_budget(1);
            }
            if (7..=8).contains(&step) {
                let stats = renderer.scene_draw_stats();
                assert_eq!(stats.resident_table_slots, 0);
                assert_eq!(stats.resident_table_gpu_bytes, 0);
            }
            if step == 8 {
                renderer.set_scene_instance_budget(8 * 1024 * 1024);
            }
            if step == 10 && metal {
                assert!(after.resident_table_views > before.resident_table_views);
            }
        }
    }
    Ok(())
}

#[test]
fn resident_growth_preserves_slots_shadow_and_picking() -> Result<(), Box<dyn std::error::Error>> {
    let mut aot = App::Native(traffic_ui::Traffic::new());
    let mut dynamic = interpreted()?;
    aot.reset(false)?;
    dynamic.reset(false)?;
    let (first, device) = HeadlessRendererStartup::start().finish(&aot.scene(false)?)?;
    let mut drawers = [first, Renderer::with_device(device.clone())?];
    let mut reference = Renderer::with_device(device)?;
    reference.use_reference_batches()?;
    let mut pool = fleet();
    let stable = pool.handle(12).unwrap();
    let mut len = 1000usize;
    let input = Interaction::default();
    for (step, target) in [1000, 1001, 1002, 1152, 1153, 1130, 1180]
        .into_iter()
        .enumerate()
    {
        while len < target {
            pool.insert(pose(len, 0.25)).unwrap();
            len += 1;
        }
        while len > target {
            assert!(pool.remove(pool.handle(len - 1).unwrap()));
            len -= 1;
        }
        assert_eq!(pool.index(stable), Some(12));
        let mut expected = None;
        for (app, renderer) in [&mut aot, &mut dynamic].into_iter().zip(&mut drawers) {
            app.publish(&mut pool)?;
            app.range(0, 2000)?;
            let mut scene = view(app.scene(true)?)?;
            let shadow = step >= 2;
            let gpu_fit = shadow && step != 5;
            renderer.set_gpu_shadow_fitting(gpu_fit);
            if step == 1 || step == 4 {
                highlight(&mut scene, 2);
            }
            let view = &mut scene.children_mut()[0];
            view.write_input("shadows", shadow);
            view.write_input("shadow-map-size", 256_i64);
            view.write_input("width", xrack_runtime::Length(640.));
            view.write_input("height", xrack_runtime::Length(360.));
            let before = renderer.scene_draw_stats();
            let image = renderer.snapshot(&scene, 640, 360, 1., &input)?.rgba;
            let after = renderer.scene_draw_stats();
            let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                scene.children[0].properties.get("model")
            else {
                panic!()
            };
            if step > 0 && renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                assert!(!model.geometry_materialized(), "full expansion at {step}");
                assert_eq!(
                    after.resident_growths - before.resident_growths,
                    u64::from(step == 1 || step == 4)
                );
                if step == 1 || step == 4 {
                    assert!(after.resident_migrated_bytes > before.resident_migrated_bytes);
                }
                assert_eq!(
                    after.resident_shadow_fits > before.resident_shadow_fits,
                    gpu_fit
                );
            }
            assert_eq!(model.objects().len(), 10 * len + 4);
            assert_eq!(
                model.objects()[len - 1].instance_order().unwrap().ordinal,
                len as u32 - 1
            );
            if expected.is_none() {
                expected = Some(reference.snapshot(&scene, 640, 360, 1., &input)?.rgba);
            }
            assert!(
                Some(&image) == expected.as_ref(),
                "mismatch at growth step {step}"
            );
        }
    }
    Ok(())
}

#[test]
fn alternating_pools_retain_local_rows_and_camera_occlusion_is_independent()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::scene3d::InstanceChunks3D;
    let mut aot = App::Native(traffic_ui::Traffic::new());
    let mut interpreter = interpreted()?;
    aot.reset(true)?;
    interpreter.reset(true)?;
    let (renderer, device) = HeadlessRendererStartup::start().finish(&aot.scene(false)?)?;
    let mut drawers = [renderer, Renderer::with_device(device.clone())?];
    let mut reference = Renderer::with_device(device)?;
    reference.use_reference_batches()?;
    let mut pools = [fleet(), fleet()];
    let mut chunks = InstanceChunks3D::default();
    for tick in 0..10u32 {
        let slot = usize::from((tick / 2) % 2 != 0);
        let pool = &mut pools[slot];
        edit(pool, tick)?;
        let id = slot as u64;
        assert!(chunks.publish(id, Point3D::default(), pool.snapshot(), 4.0));
        let table = chunks.get(id).unwrap();
        let mut expected = None;
        for (app, renderer) in [&mut aot, &mut interpreter].into_iter().zip(&mut drawers) {
            match app {
                App::Native(ui) => ui.set_fleet(table.clone()),
                App::Dynamic(ui) => ui.set("fleet", Value::InstanceTable3D(table.clone()))?,
            }
            let mut scene = view(app.scene(true)?)?;
            let fit = tick >= 4 && !tick.is_multiple_of(2);
            renderer.set_gpu_shadow_fitting(fit);
            let v = &mut scene.children_mut()[0];
            v.write_input("width", xrack_runtime::Length(640.));
            v.write_input("height", xrack_runtime::Length(360.));
            v.write_input("shadows", tick >= 4);
            v.write_input("shadow-map-size", 256_i64);
            let depth = tick == 9;
            v.write_input("depth-prepass", depth);
            let before = renderer.scene_draw_stats();
            let output = renderer
                .snapshot(&scene, 640, 360, 1., &Interaction::default())?
                .rgba;
            let after = renderer.scene_draw_stats();
            if tick >= 4 && renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                assert_eq!(
                    after.gpu_local_transform_bytes - before.gpu_local_transform_bytes,
                    240,
                    "tick {tick}"
                );
                assert_eq!(after.resident_patch_rows - before.resident_patch_rows, 5);
                assert_eq!(
                    after.deferred_visibility_views - before.deferred_visibility_views,
                    u64::from(!depth)
                );
                assert_eq!(
                    after.resident_shadow_fits > before.resident_shadow_fits,
                    fit
                );
                assert_eq!(after.resident_table_slots, 2);
            }
            if expected.is_none() {
                expected = Some(
                    reference
                        .snapshot(&scene, 640, 360, 1., &Interaction::default())?
                        .rgba,
                );
            }
            assert!(expected.as_ref() == Some(&output), "chunk mismatch {tick}");
            if tick == 9 {
                renderer.set_scene_instance_budget(800000);
                let stats = renderer.scene_draw_stats();
                assert!(stats.resident_table_gpu_bytes <= 800000);
                if renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                    assert_eq!(stats.resident_table_slots, 1);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn mixed_lod_uses_level_materials_and_keeps_ordinary_siblings()
-> Result<(), Box<dyn std::error::Error>> {
    let mut aot = App::Native(traffic_ui::Traffic::new());
    let mut interpreter = interpreted()?;
    for app in [&mut aot, &mut interpreter] {
        app.adaptive(true)?;
        app.reset(true)?;
    }
    let (renderer, device) = HeadlessRendererStartup::start().finish(&aot.scene(false)?)?;
    let mut drawers = [renderer, Renderer::with_device(device.clone())?];
    let mut independent = Renderer::with_device(device)?;
    independent.use_reference_batches()?;
    for step in 0..3 {
        let mut expected = None;
        for (app, renderer) in [&mut aot, &mut interpreter].into_iter().zip(&mut drawers) {
            let scene = view(app.scene(true)?)?;
            let before = renderer.scene_draw_stats();
            let output = renderer
                .snapshot(&scene, 3840, 2160, 2., &Interaction::default())?
                .rgba;
            let after = renderer.scene_draw_stats();
            if renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                assert!(after.gpu_lod_batches - before.gpu_lod_batches > 11);
                if step > 0 {
                    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                        scene.children[0].properties.get("model")
                    else {
                        panic!("missing fleet")
                    };
                    assert!(
                        !model.geometry_materialized(),
                        "expanded automatic LOD at {step}"
                    );
                    assert_eq!(after.resident_table_views - before.resident_table_views, 1);
                    assert_eq!(
                        after.resident_lod_plan_hits - before.resident_lod_plan_hits,
                        1
                    );
                }
                assert!(after.material_palette_binds > before.material_palette_binds);
                let rows = counts(renderer)?;
                assert!(rows.len() > 61);
                assert!(rows.iter().any(|&n| n > 1));
                assert!(rows.iter().any(|&n| n == 0));
                assert_eq!(rows.last().copied(), Some(4));
            }
            if expected.is_none() {
                let image = independent
                    .snapshot(&scene, 3840, 2160, 2., &Interaction::default())?
                    .rgba;
                if renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                    assert_eq!(counts(renderer)?, counts(&independent)?);
                }
                expected = Some(image);
            }
            assert!(
                expected.as_ref() == Some(&output),
                "LOD palette mismatch at step {step}"
            );
        }
    }
    Ok(())
}

#[test]
fn predicted_chunks_publish_to_both_hosts_and_expire_under_pressure()
-> Result<(), Box<dyn std::error::Error>> {
    use xrack_runtime::{
        Bounds3D,
        scene3d::{ChunkSpec3D, InstanceStream3D, SceneCamera, StreamBudget3D},
    };
    let mut aot = App::Native(traffic_ui::Traffic::new());
    let mut dynamic = interpreted()?;
    aot.reset(true)?;
    dynamic.reset(true)?;
    let (first, device) = HeadlessRendererStartup::start().finish(&aot.scene(false)?)?;
    let mut renderers = [first, Renderer::with_device(device)?];
    let mut expected = None;
    for (app, renderer) in [&mut aot, &mut dynamic].into_iter().zip(&mut renderers) {
        let root = view(app.scene(false)?)?;
        let lens = SceneCamera::for_view(&root.children[0], [1920., 1080.])
            .ok_or("missing traffic lens")?;
        let catalog = (0..100).map(|key| {
            let x = key as f64 * 500.;
            ChunkSpec3D {
                key,
                origin: Point3D::new(x, 0., 0.),
                radius: 5.,
                bytes: 800_000,
                bounds: Bounds3D::new(
                    Point3D::new(x - 205., -120., -6.),
                    Point3D::new(x + 205., 120., 6.),
                ),
            }
        });
        let mut stream = InstanceStream3D::new(catalog).ok_or("invalid traffic catalog")?;
        let config = StreamBudget3D {
            bytes: 1_600_000,
            max_in_flight: 2,
            margin: 20.,
        };
        let frame = stream.update(&lens, [500., 0., 0.], config).unwrap();
        assert_eq!(
            frame.requests.iter().map(|r| r.key).collect::<Vec<_>>(),
            [0, 1]
        );
        assert!(frame.visible.is_empty());
        for job in frame.requests {
            job.complete(fleet().snapshot());
        }
        let mut frame = stream.update(&lens, [500., 0., 0.], config).unwrap();
        assert_eq!(frame.visible.len(), 1);
        assert!(stream.ready().get(1).is_some());
        let (_, _, table) = frame.visible.pop().unwrap();
        match app {
            App::Native(ui) => ui.set_fleet(table),
            App::Dynamic(ui) => ui.set("fleet", Value::InstanceTable3D(table))?,
        }
        let scene = view(app.scene(true)?)?;
        let image = renderer
            .snapshot(&scene, 960, 540, 1., &Interaction::default())?
            .rgba;
        if let Some(prior) = &expected {
            assert!(&image == prior);
        } else {
            expected = Some(image);
        }
        let frame = stream
            .update(
                &lens,
                [500., 0., 0.],
                StreamBudget3D {
                    bytes: 800_000,
                    ..config
                },
            )
            .unwrap();
        assert_eq!(frame.evicted, [1]);
        assert_eq!(frame.visible[0].0, 0);
    }
    Ok(())
}

#[test]
fn mixed_lod_shadows_and_early_depth_match_reference_across_cache_resets()
-> Result<(), Box<dyn std::error::Error>> {
    let mut aot = App::Native(traffic_ui::Traffic::new());
    let mut interpreter = interpreted()?;
    for app in [&mut aot, &mut interpreter] {
        app.adaptive(true)?;
        app.reset(true)?;
    }
    let (renderer, device) = HeadlessRendererStartup::start().finish(&aot.scene(false)?)?;
    let mut renderers = [renderer, Renderer::with_device(device.clone())?];
    let mut reference = Renderer::with_device(device)?;
    reference.use_reference_batches()?;
    for (tick, phase) in [0, 1, 2, 3, 0, 1, 3].into_iter().enumerate() {
        let mut expected = None;
        for (app, renderer) in [&mut aot, &mut interpreter].into_iter().zip(&mut renderers) {
            let fit = tick >= 2;
            renderer.set_gpu_shadow_fitting(fit);
            let scene = mixed_view(app, phase)?;
            let input = Interaction::default();
            let old = renderer.scene_draw_stats();
            let image = renderer.snapshot(&scene, 960, 540, 1., &input)?.rgba;
            let now = renderer.scene_draw_stats();
            if tick > 0 && renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                    scene.children[0].properties.get("model")
                else {
                    panic!()
                };
                assert!(!model.geometry_materialized(), "expanded at {tick}");
                assert_eq!(now.resident_table_views - old.resident_table_views, 1);
                assert_eq!(
                    now.resident_shadow_fits > old.resident_shadow_fits,
                    fit && phase != 0
                );
                assert_eq!(
                    now.deferred_visibility_views > old.deferred_visibility_views,
                    phase == 1 || phase == 3
                );
                assert_eq!(now.gpu_lod_batches > old.gpu_lod_batches, phase == 0);
            }
            if expected.is_none() {
                expected = Some(reference.snapshot(&scene, 960, 540, 1., &input)?.rgba);
            }
            assert!(
                expected.as_ref() == Some(&image),
                "mixed depth mismatch at {tick}"
            );
        }
    }
    for (app, renderer) in [&mut aot, &mut interpreter].into_iter().zip(&mut renderers) {
        soak(app, renderer, 2)?;
    }
    Ok(())
}

#[test]
fn ecs_poses_patch_only_changed_rows_in_both_hosts() -> Result<(), Box<dyn std::error::Error>> {
    use xrack_ecs::World;
    use xrack_game::{Instance3D, InstanceBatches};
    use xrack_runtime::scene3d::Transform3D;
    fn vehicle(slot: usize, offset: f64) -> Instance3D<u8> {
        let p = pose(slot, offset);
        Instance3D {
            prefab: 1,
            transform: Transform3D::from_trs(p.position, p.orientation.unwrap(), p.scale),
        }
    }
    let mut world = World::new();
    let ids: Vec<_> = (0..1000)
        .map(|slot| world.spawn((vehicle(slot, 0.),)))
        .collect();
    let mut batches = InstanceBatches::<u8>::default();
    let mut apps = [App::Native(traffic_ui::Traffic::new()), interpreted()?];
    for app in &mut apps {
        app.reset(false)?;
        app.range(0, 1000)?;
    }
    let (first, device) = HeadlessRendererStartup::start().finish(&apps[0].scene(false)?)?;
    let mut drawers = [first, Renderer::with_device(device.clone())?];
    let mut reference = Renderer::with_device(device)?;
    reference.use_reference_batches()?;
    let input = Interaction::default();
    for tick in 0..5 {
        if tick > 0 {
            world
                .insert(ids[440], vehicle(440, tick as f64 * 0.5))
                .unwrap();
            world.insert(ids[555], vehicle(555, 0.)).unwrap(); // unchanged transform
        }
        if tick == 3 {
            world.insert(ids[441], vehicle(441, 0.75)).unwrap();
            world.insert(ids[705], vehicle(705, -0.5)).unwrap();
        }
        assert_eq!(batches.sync_world(&world)?, [1]);
        let mut expected = None;
        for (app, renderer) in apps.iter_mut().zip(&mut drawers) {
            app.publish_table(batches.table(1).unwrap().clone())?;
            let mut scene = view(app.scene(true)?)?;
            let viewport = &mut scene.children_mut()[0];
            viewport.write_input("width", xrack_runtime::Length(640.));
            viewport.write_input("height", xrack_runtime::Length(360.));
            let before = renderer.scene_draw_stats();
            let image = renderer.snapshot(&scene, 640, 360, 1., &input)?.rgba;
            let after = renderer.scene_draw_stats();
            if tick >= 2 && renderer.device.adapter_info().backend == wgpu::Backend::Metal {
                let (rows, ranges) = if tick == 3 { (3, 2) } else { (1, 1) };
                assert_eq!(after.resident_patch_rows - before.resident_patch_rows, rows);
                assert_eq!(
                    after.resident_patch_ranges - before.resident_patch_ranges,
                    ranges
                );
                assert_eq!(
                    after.gpu_local_transform_bytes - before.gpu_local_transform_bytes,
                    rows * 48
                );
            }
            if expected.is_none() {
                expected = Some(reference.snapshot(&scene, 640, 360, 1., &input)?.rgba);
            }
            assert!(
                expected.as_ref() == Some(&image),
                "ECS traffic pixels differ at tick {tick}"
            );
        }
    }
    Ok(())
}
