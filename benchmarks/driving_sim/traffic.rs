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
        view.properties.remove(name);
    }
    view.properties.insert("shadows", Value::Bool(false));
    view.properties
        .insert("ambient-intensity", Value::Float(0.0));
    view.properties
        .insert("render-mode", Value::from("offscreen".to_owned()));
}

fn view(mut scene: Node) -> Node {
    let mut view = scene.children.remove(0);
    for name in ["x", "y", "clip", "background"] {
        view.properties.remove(name);
    }
    configure_common_lighting(&mut view);
    let mut root = Node::new(ItemKind::Window, None);
    root.children.push(view);
    root
}
enum App {
    Native(traffic_ui::Traffic),
    Dynamic(xrack_interpreter::Instance),
}
impl App {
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
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use clap::Parser;
    let options = Options::parse();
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
    app.reset(!options.open)?;
    let (mut renderer, _device) = HeadlessRendererStartup::start().finish(&app.scene(false)?)?;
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
                let mut scene = view(app.scene(true)?);
                if options.hiz {
                    scene.children[0]
                        .properties
                        .insert("depth-prepass", true.into());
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
                if let Some(Value::SceneObjects(model)) = scene.children[0].properties.get("model")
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
            if verify && stats.gpu_material_commands > baseline.gpu_material_commands {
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
                "slots={} table_views={} table_runs={} table_rows={} expanded_frames={}",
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
            let mut scene = view(app.scene(true)?);
            if hiz {
                scene.children[0]
                    .properties
                    .insert("depth-prepass", true.into());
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
            scene.children[0]
                .properties
                .insert("frustum-culling", Value::Bool(false));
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
        let scene = view(native.scene(true)?);
        let runtime = view(dynamic.scene(true)?);
        let mut expected_pixels = None;
        for (renderer, frame) in [(&mut aot, &scene), (&mut interpreter, &runtime)] {
            let before = renderer.scene_draw_stats();
            let actual = renderer.snapshot(frame, 3840, 2160, 2., &input)?;
            let after = renderer.scene_draw_stats();
            let steady = !matches!(step, 0 | 3 | 6);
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
                    let Some(Value::SceneObjects(model)) = frame.children[0].properties.get("model") else {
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
            let mut scene = view(app.scene(true)?);
            let v = &mut scene.children[0];
            for (k, val) in [
                ("depth-prepass", depth),
                ("ambient-occlusion", ao),
                ("shadows", shadow),
            ] {
                v.set_property(k, val.into());
            }
            v.set_property("shadow-map-size", Value::Int(256));
            v.set_property("ambient-intensity", Value::Float(0.4));
            v.set_property("width", xrack_runtime::Length(640.).into());
            v.set_property("height", xrack_runtime::Length(360.).into());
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
