//! A deterministic, fixed-step playthrough. Only the first (warmup)
// round reads back images. Each measured step waits for GPU completion.
use lantern_relay_ui::LanternRelay;
use serde_json::json;
use std::{path::Path, time::Instant};
use xrack_layout::{Interaction, Size, StackTransitions, TextMeasurer, WindowSession};
use xrack_renderer_wgpu::{RenderDevice, Renderer};
use xrack_runtime::{Component, FocusRequests};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn check_frame(
    renderer: &Renderer,
    texture: &wgpu::Texture,
    output: Option<&Path>,
    materials: bool,
) -> Result {
    let mut rgba = gpu_readback::read_texture(renderer, texture)?;
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    // Reject an empty material pass even on a successful playthrough.
    // The moon is emitted by a separate map and the window arch is in
    // the albedo source. Both remain clear of the player and end card.
    let scale = texture.height() as f32 / 576.;
    let pixel = |x: f32, y: f32| {
        let column = ((32. + x) * scale) as usize;
        let row = ((64. + y) * scale) as usize;
        let at = 4 * (row * texture.width() as usize + column);
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    };
    let moon = pixel(518., 92.);
    let arch = pixel(410., 70.);
    let maps = renderer.scene_draw_stats().item_texture_allocations;
    let required = if materials { 5 } else { 3 };
    if moon[0] < 155 || moon[1] < 155 || arch[2] < 95 || maps < required {
        return Err(format!(
            "incomplete lantern buffers: {maps} allocations, moon {moon:?}, arch {arch:?}"
        )
        .into());
    }
    if let Some(path) = output {
        xrack_assets::write_rgba_png(
            std::fs::File::create(path)?,
            [texture.width(), texture.height()],
            &rgba,
        )?;
    }
    Ok(())
}

fn main() -> Result {
    let mut args = std::env::args_os().skip(1);
    let mut scale = 1.875;
    let mut materials = true;
    let mut local_shadows = true;
    let mut moonlight = false;
    let mut profile = false;
    let mut grid_shadows = false;
    let mut snapshots = None;
    let mut sequence = None;
    while let Some(arg) = args.next() {
        if arg == "--uhd" {
            scale = 3.75;
        } else if arg == "--moonlight" {
            moonlight = true;
        } else if arg == "--profile" {
            profile = true;
        } else if arg == "--grid" {
            grid_shadows = true;
        } else if arg == "--full-mask" {
            local_shadows = false;
        } else if arg == "--flat" {
            materials = false;
        } else if arg == "--sequence" {
            sequence = Some(std::path::PathBuf::from(
                args.next().ok_or("missing sequence directory")?,
            ));
        } else if arg == "--capture" {
            snapshots = Some(std::path::PathBuf::from(
                args.next().ok_or("missing capture directory")?,
            ));
        } else {
            return Err(
                "usage: lantern_relay_bench [--uhd] [--moonlight] [--profile] [--flat] [--full-mask | --grid] [--capture directory | --sequence new-directory]"
                    .into(),
            );
        }
    }
    if let Some(dir) = &sequence {
        if snapshots.is_some() || profile {
            return Err("--sequence exports a single replay without profiling or --capture".into());
        }
        // Never mix two runs or replace existing frames.
        std::fs::create_dir(dir)?;
    }
    if let Some(dir) = snapshots.as_ref() {
        std::fs::create_dir_all(dir)?;
    }
    lantern_relay_ui::xrack_assets()?.verify()?;
    let mut app = LanternRelay::new();
    app.set_realtime(false);
    app.set_demo(true);
    app.set_materials(materials);
    app.set_moonlight(moonlight);
    if grid_shadows && !local_shadows {
        return Err("choose either --grid or --full-mask".into());
    }
    app.set_local_shadows(local_shadows);
    app.set_grid_shadows(grid_shadows);
    // Both resolutions cover the same 16:9 window. The 5:3 design area
    // keeps its aspect and logical light positions at either density.
    let view = Size::new(1024., 576.);
    let mut window = WindowSession::default();
    window.publish_size(&app, view);
    let mut input = Interaction::default();
    let focus = FocusRequests::default();
    let transitions = StackTransitions::default();
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    let width = (view.width * scale) as u32;
    let height = (view.height * scale) as u32;
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Lantern Relay"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let info = renderer.adapter.get_info();
    let mut samples = [const { Vec::new() }; 4];
    let mut phases = [const { Vec::new() }; 7];
    let mut trail_peak = 0;
    let mut blending = 0;
    let mut warm = 0;
    let mut last = None;
    let rounds = if sequence.is_some() { 0 } else { 3 };
    let mut warm_texels = 0;
    for round in 0..=rounds {
        app.invoke_reset();
        let mut pickup = None;
        let mut score = 0;
        for step in 1..=300 {
            let start = Instant::now();
            app.invoke_demo_step();
            let updated = Instant::now();
            let frame = window.prepare_component(
                &app,
                app.render_shared(),
                &input,
                renderer.text.typography_revision(),
                |scene, size, previous| {
                    renderer.prepare_scene_recycling(&app, scene, size, &input, previous)
                },
            );
            input.reconcile_frame(&frame, None);
            {
                let _context = focus.enter();
                if !window.dispatch_component_events(&mut app, frame.scene()) {
                    return Err("unstable frame".into());
                }
                input.apply_focus_requests(frame.scene(), frame.layout(), focus.drain());
            }
            let prepared = Instant::now();
            let mut draw = || {
                renderer.draw_window_prepared(
                    frame.scene(),
                    frame.layout(),
                    &target,
                    scale,
                    &input,
                    &transitions,
                )
            };
            let measured = if profile {
                let (result, timing) = xrack_renderer_wgpu::measure_encoding(draw);
                result?;
                Some(timing)
            } else {
                draw()?;
                None
            };
            let submitted = Instant::now();
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            let done = Instant::now();
            if round > 0 {
                if let Some(timing) = measured {
                    for (series, ns) in phases.iter_mut().zip(timing.wall_ns) {
                        series.push(ns);
                    }
                }
                for (values, delta) in samples.iter_mut().zip([
                    updated - start,
                    prepared - updated,
                    submitted - prepared,
                    done - submitted,
                ]) {
                    values.push(delta.as_nanos() as u64);
                }
            } else {
                warm += 1;
                trail_peak = trail_peak.max(app.get_trail_count());
                blending += usize::from(app.get_blending());
                if score != app.get_score() {
                    score = app.get_score();
                    pickup = Some(step + 8);
                }
                if let Some(dir) = &sequence {
                    let path = dir.join(format!("frame-{step:04}.png"));
                    check_frame(&renderer, &target, Some(&path), materials)?;
                } else if pickup == Some(step) || app.get_won() {
                    let path = snapshots.as_ref().map(|dir| {
                        if app.get_won() {
                            dir.join("exit.png")
                        } else {
                            dir.join(format!("beacon-{score}.png"))
                        }
                    });
                    check_frame(&renderer, &target, path.as_deref(), materials)?;
                }
            }
            last = Some(frame);
            if app.get_won() {
                break;
            }
        }
        if round == 0 {
            warm_texels = renderer.scene_draw_stats().lit_layer_texels;
        }
        if !app.get_ready() || !app.get_won() || app.get_score() != 3 || app.get_ticks() != warm {
            return Err(format!("incomplete replay {round} at tick {}", app.get_ticks()).into());
        }
    }
    if moonlight != (trail_peak > 0) || moonlight != (blending > 0) {
        return Err("moonlight effects did not match the requested mode".into());
    }
    drop(last);
    if sequence.is_some() {
        println!(
            "{}",
            json!({"case":"lantern-relay","frames":warm,"fps":60,"size":[width,height],
            "moonlight":moonlight,"grid_shadows":grid_shadows,"blending_steps":blending,
            "trail_peak":trail_peak,"adapter":info.name,"backend":format!("{:?}",info.backend)})
        );
        return Ok(());
    }
    let quantiles = |mut values: Vec<u64>| {
        values.sort_unstable();
        [50, 95, 99].map(|q| values[(values.len() * q).div_ceil(100) - 1])
    };
    let totals = (0..samples[0].len())
        .map(|i| samples.iter().map(|v| v[i]).sum::<u64>())
        .collect::<Vec<_>>();
    let over = totals.iter().filter(|&&t| t > 16_666_666).count();
    let stats = renderer.scene_draw_stats();
    if grid_shadows && stats.lit_layer_texels != warm_texels {
        return Err("static grid was redrawn".into());
    }
    println!(
        "{}",
        json!({
            "case":"lantern-relay","size":[width,height],"design":[960,576],"scale":scale,
            "adapter":info.name,"driver":info.driver_info,"backend":format!("{:?}",info.backend),
            "rounds":rounds,"frames":totals.len(),"warmup":warm,"materials":materials,
            "local_shadows":local_shadows&&!grid_shadows,"grid_shadows":grid_shadows,"moonlight":moonlight,"trail_peak":trail_peak,
            "blending_steps":blending,
            "encoding_ns_p50_p95_p99":profile.then(||phases.map(quantiles)),
            "measured_map_texels":stats.lit_layer_texels - warm_texels,
            "map_allocations":stats.item_texture_allocations,
            "map_reuses":stats.item_texture_reuses,
            "map_draws":stats.item_texture_captures,
            "over_60hz_budget":over,"ns_p50_p95_p99":quantiles(totals),
            "stage_ns_p50_p95_p99":samples.map(quantiles)
        })
    );
    Ok(())
}
