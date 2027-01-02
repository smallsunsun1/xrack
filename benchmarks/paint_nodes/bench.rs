//! Manual offscreen and retained-window workloads.
mod paint_nodes;
mod retained;
use paint_fixtures::{TestResult, dashboard_scene};
use std::rc::Rc;
use xrack_layout::{FrameCache, Interaction, Size, StackTransitions};
use xrack_renderer_wgpu::{RenderDevice, Renderer, WindowDamage};

#[test]
#[ignore]
fn benchmark_independent_damaged_tiles() -> TestResult {
    use std::time::{Duration, Instant};
    use xrack_runtime::Color;

    let updates = std::env::var("XRACK_DAMAGE_BENCH_UPDATES")
        .map_or(Ok(8), |value| value.parse::<usize>())?;
    assert!((1..=256).contains(&updates));
    let overlays = std::env::var_os("XRACK_DAMAGE_BENCH_OVERLAYS").is_some();
    let unique_colors = std::env::var_os("XRACK_DAMAGE_BENCH_UNIQUE_COLORS").is_some();
    let copy_target = std::env::var_os("XRACK_DAMAGE_BENCH_COPY_TARGET").is_some();
    let force_damage = std::env::var_os("XRACK_DAMAGE_BENCH_FORCE_DAMAGE").is_some();
    let stride = if std::env::var_os("XRACK_DAMAGE_BENCH_CLUSTERED").is_some() {
        1
    } else {
        341
    };
    let scale = 2.0;
    let viewport = Size::new(960.0, 540.0);
    let input = Interaction::default();
    let transitions = StackTransitions::default();
    let mut cache = FrameCache::default();
    let mut scene = Rc::new(dashboard_scene(64, 64, overlays));
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    renderer.set_window_damage_forced(force_damage);
    let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
    if copy_target {
        usage |= wgpu::TextureUsages::COPY_DST;
    }
    let targets = [(); 2].map(|()| {
        renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dashboard benchmark destination"),
            size: wgpu::Extent3d {
                width: 1920,
                height: 1080,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage,
            view_formats: &[],
        })
    });
    let mut times = Vec::new();
    let mut phases = [Vec::new(), Vec::new(), Vec::new()];
    let mut pieces = 0;
    let mut full = 0;
    let mut partial = 0;
    let mut unchanged = 0;
    for step in 0..192 {
        let start = Instant::now();
        let tint = if unique_colors {
            Color(0x465381ff + step as u32 * 0x00010300)
        } else {
            Color([0x818ac4ff, 0xc6934fff][step / 16 % 2])
        };
        let base = (step % 16) * 249 + 13;
        let mut tiles = Rc::make_mut(&mut scene)
            .stored_at_mut(&[0])
            .ok_or("missing tile group")?
            .children_mut();
        for offset in 0..updates {
            let index = (base + offset * stride) % 4096;
            tiles[index].write_input("background", tint);
        }
        let prepared = cache.prepare_reusing(scene.clone(), viewport, &input, |scene, _| {
            let layout = renderer.layout_with_input(&scene, viewport, &input);
            (scene, layout)
        });
        renderer.use_prepared_frame(&prepared);
        let prepared_at = Instant::now();
        let work = renderer.draw_window_prepared(
            prepared.scene(),
            prepared.layout(),
            &targets[step % 2],
            scale,
            &input,
            &transitions,
        )?;
        let submitted_at = Instant::now();
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })?;
        if step >= 32 {
            let finished_at = Instant::now();
            times.push((finished_at - start).as_secs_f64() * 1000.0);
            phases[0].push(prepared_at - start);
            phases[1].push(submitted_at - prepared_at);
            phases[2].push(finished_at - submitted_at);
            match work {
                WindowDamage::Full => full += 1,
                WindowDamage::Unchanged => unchanged += 1,
                WindowDamage::Partial { .. } => {
                    partial += 1;
                    pieces += 1;
                }
                WindowDamage::PartialRegions(regions) => {
                    partial += 1;
                    pieces += regions.rectangles().len();
                }
            }
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "dashboard updates={updates} overlays={overlays} unique_colors={unique_colors} force_damage={force_damage} full={full} partial={partial} unchanged={unchanged} regions={pieces} p50={:.6} p95={:.6}",
        times[79], times[151],
    );
    for (phase, samples) in ["prepare", "draw", "gpu_wait"].into_iter().zip(&mut phases) {
        samples.sort_unstable();
        println!(
            "{phase}_ms p50={:.6} p95={:.6}",
            samples[79].as_secs_f64() * 1000.0,
            samples[151].as_secs_f64() * 1000.0,
        );
    }
    Ok(())
}
