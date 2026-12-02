use canvas_benchmark_ui::CanvasBenchmark;
use runfiles::Runfiles;
use std::{
    env, fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use xrack_interpreter::{HostValue, Program};
use xrack_layout::{Size, StackTransitions};
use xrack_renderer_femtovg::{RenderDevice, Renderer, WindowDamage};
use xrack_runtime::Component;
use xrack_testing::UiDriver;

const WIDTH: u32 = 512;
const HEIGHT: u32 = 288;
const WARMUP: usize = 24;
const FRAMES: usize = 120;

fn percentiles(mut times: Vec<f64>) -> serde_json::Value {
    times.sort_by(f64::total_cmp);
    serde_json::json!({
        "p50": times[(50 * times.len()).div_ceil(100) - 1],
        "p95": times[(95 * times.len()).div_ceil(100) - 1],
    })
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn measure<C: Component>(
    renderer: &mut Renderer,
    component: C,
    scenario: &str,
    frames: usize,
    retained: bool,
    update: impl Fn(&mut C, bool),
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let size = Size::new(WIDTH as f32, HEIGHT as f32);
    let mut ui = UiDriver::headless(component, size);
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Canvas benchmark"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut prepare = Vec::with_capacity(frames);
    let mut submit = Vec::with_capacity(frames);
    let mut total = Vec::with_capacity(frames);
    let mut damage = [0usize; 3];
    for frame in 0..WARMUP + frames {
        let start = Instant::now();
        if scenario != "static" {
            ui.update(|component| update(component, frame % 2 == 0));
        }
        let prepared = Instant::now();
        if retained {
            let work = renderer.draw_window_prepared(
                ui.scene(),
                ui.prepared_frame().layout(),
                &target,
                1.0,
                ui.input(),
                &StackTransitions::default(),
            )?;
            if frame >= WARMUP {
                damage[match work {
                    WindowDamage::Full => 0,
                    WindowDamage::Partial { .. } | WindowDamage::PartialRegions(_) => 1,
                    WindowDamage::Unchanged => 2,
                }] += 1;
            }
        } else {
            renderer.draw_with_layout(ui.scene(), ui.layout(), &target, 1.0, ui.input())?;
        }
        let submitted = Instant::now();
        renderer.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })?;
        if frame >= WARMUP {
            prepare.push(ms(prepared - start));
            submit.push(ms(submitted - prepared));
            total.push(ms(start.elapsed()));
        }
    }
    if let Some(path) = env::var_os("XRACK_CANVAS_SNAPSHOT") {
        let pixels = gpu_readback::read_texture(renderer, &target)?;
        let expected = renderer
            .snapshot(ui.scene(), WIDTH, HEIGHT, 1.0, ui.input())?
            .rgba;
        assert_eq!(
            pixels.iter().zip(&expected).position(|(a, b)| a != b),
            None,
            "canvas incremental image differs from a full repaint"
        );
        fs::write(path, pixels)?;
    }
    Ok(serde_json::json!({
        "prepare_ms": percentiles(prepare), "submit_ms": percentiles(submit), "total_ms": percentiles(total),
        "damage": {"full": damage[0], "partial": damage[1], "unchanged": damage[2]},
    }))
}

#[test]
fn canvas_offscreen() -> Result<(), Box<dyn std::error::Error>> {
    let backend = env::var("XRACK_CANVAS_BACKEND").unwrap_or_else(|_| "aot".into());
    let scenario = env::var("XRACK_CANVAS_SCENARIO").unwrap_or_else(|_| "sparse".into());
    let shape = env::var("XRACK_CANVAS_SHAPE").unwrap_or_else(|_| "rectangle".into());
    let retained = env::var("XRACK_CANVAS_RENDER").as_deref() != Ok("full");
    let vectors = shape == "path";
    let count = if vectors { 128 } else { 512 };
    let frames = env::var("XRACK_CANVAS_FRAMES")
        .ok()
        .map_or(Ok(FRAMES), |v| v.parse::<usize>())?;
    assert!(frames > 0 && matches!(scenario.as_str(), "static" | "sparse" | "rebuild"));
    let gpu = pollster::block_on(RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    if env::var_os("XRACK_CANVAS_FORCE_DAMAGE").is_some() {
        renderer.set_window_damage_forced(true);
    }
    let stats = match backend.as_str() {
        "aot" => {
            let mut canvas = CanvasBenchmark::new();
            canvas.invoke_configure(count, vectors);
            measure(
                &mut renderer,
                canvas,
                &scenario,
                frames,
                retained,
                |canvas, alternate| {
                    if scenario == "sparse" {
                        canvas.invoke_update_one(alternate);
                    } else {
                        canvas.invoke_rebuild(alternate);
                    }
                },
            )?
        }
        "interpreter" => {
            let workload = PathBuf::from(env::var("XRACK_CANVAS_WORKLOAD")?);
            let path = if workload.is_absolute() {
                workload
            } else {
                Runfiles::create()?
                    .rlocation(workload)
                    .ok_or("canvas workload is missing")?
            };
            let prepared = xrack_compiler::prepare_preview(
                &fs::read_to_string(&path)?,
                &path.to_string_lossy(),
                Default::default(),
            )?;
            let program = Program::from_module(&prepared.module)?;
            let canvas = program.create("CanvasBenchmark")?;
            canvas.invoke(
                "configure",
                &[HostValue::Int(count), HostValue::Bool(vectors)],
            )?;
            let callback = if scenario == "sparse" {
                "update-one"
            } else {
                "rebuild"
            };
            measure(
                &mut renderer,
                canvas,
                &scenario,
                frames,
                retained,
                |canvas, alternate| {
                    canvas
                        .invoke(callback, &[HostValue::Bool(alternate)])
                        .expect("canvas update");
                },
            )?
        }
        _ => return Err("invalid XRACK_CANVAS_BACKEND".into()),
    };
    let gpu = renderer.adapter.get_info();
    println!(
        "{}",
        serde_json::json!({
            "backend": backend, "scenario": scenario, "shape": shape, "commands": count,
            "size": [WIDTH, HEIGHT], "frames": frames, "adapter": gpu.name,
            "graphics": format!("{:?}", gpu.backend), "retained": retained, "stats": stats,
        })
    );
    Ok(())
}
