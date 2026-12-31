//! Native headless GPU inventory, conformance and deterministic scene workloads.
use clap::{Parser, ValueEnum};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use xrack_renderer_wgpu::{GpuSelection, Renderer, Snapshot};
use xrack_runtime::{Component, Length, Node};
use xrack_testing::{Size, UiDriver};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, ValueEnum)]
enum Scene {
    Shadow,
    Reflection,
    Indirect,
    Lod,
    Study,
    /// A moving camera and light over the layered material comparison.
    Layers,
}

#[derive(Parser)]
struct Args {
    /// Print visible adapters without creating a device.
    #[arg(long, conflicts_with = "scene")]
    list: bool,
    /// Run an offscreen scene. The default is a device probe.
    #[arg(long, value_enum, requires = "output")]
    scene: Option<Scene>,
    /// Write the last rendered frame as RGBA8 and PNG to a new directory.
    #[arg(long)]
    output: Option<PathBuf>,
    #[arg(long,default_value_t=8,value_parser=clap::value_parser!(u32).range(0..=10000))]
    warmup: u32,
    #[arg(long,default_value_t=32,value_parser=clap::value_parser!(u32).range(1..=100000))]
    frames: u32,
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u32).range(1..=4))]
    scale: u32,
}

// Exercise the same authored materials and light rig as Surface Lab. A full
// viewport lets NGX operate on the scene without including any controls.
struct Layers {
    app: material_layers_ui::SurfaceLab,
    yaw: f64,
}

impl Layers {
    const SIZE: [u32; 2] = [960, 540];

    fn new() -> Self {
        let mut app = material_layers_ui::SurfaceLab::new();
        app.set_traced(true);
        app.set_brushed(true);
        app.set_coated(true);
        Self { app, yaw: 0. }
    }

    fn advance(&mut self, tick: u32) {
        let phase = f64::from(tick % 360).to_radians();
        self.yaw = 16. * phase.sin();
        self.app.set_lamp_angle(70. * phase.cos());
    }
}

impl Component for Layers {
    fn render(&self) -> Node {
        let Some(mut scene) = self.app.render().find("scene").cloned() else {
            // The driver rejects a missing color pass, including during warmup.
            return Node::hidden();
        };
        let [width, height] = Self::SIZE.map(f64::from);
        for (property, value) in [("x", 0.), ("y", 0.), ("width", width), ("height", height)] {
            scene.set_property(property, Length(value).into());
        }
        scene.set_property("camera-orthographic-height", 4.4.into());
        scene.set_property("camera-yaw", self.yaw.into());
        let mut root = Node::new("Window", None);
        root.set_property("width", Length(width).into());
        root.set_property("height", Length(height).into());
        root.children.push(scene);
        root
    }

    fn dispatch(&mut self, _: &str, _: &str) -> bool {
        false
    }
}

fn benchmark<C: Component>(
    gpu: &mut Renderer,
    app: C,
    size: [u32; 2],
    mut edit: impl FnMut(&mut C, u32),
    args: &Args,
) -> Result<Value> {
    let [width, height] = size.map(|n| n * args.scale);
    let mut ui = UiDriver::headless(app, Size::new(size[0] as f32, size[1] as f32));
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("GPU benchmark frame"),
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
    let require_rr = matches!(args.scene, Some(Scene::Layers))
        && std::env::var("XRACK_DLSS_RR").as_deref() == Ok("1");
    let mut times = Vec::new();
    let mut cold = 0;
    let mut peaks = serde_json::Map::new();
    let adapter = gpu.device.adapter_info();
    let software_vulkan =
        adapter.backend == wgpu::Backend::Vulkan && adapter.device_type == wgpu::DeviceType::Cpu;
    for tick in 0..args.warmup + args.frames {
        let before = gpu.scene_draw_stats();
        let start = Instant::now();
        ui.update(|app| edit(app, tick));
        ui.advance_frame(Duration::from_millis(16));
        gpu.draw_with_layout(
            ui.scene(),
            ui.layout(),
            &target,
            args.scale as f32,
            ui.input(),
        )?;
        // Software Vulkan can compile a new shadow or ray pipeline on its
        // first submission. Keep the usual deadline for every measured frame.
        let seconds = if software_vulkan && tick < args.warmup {
            90
        } else {
            20
        };
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(seconds)),
            })
            .map_err(|error| {
                format!(
                    "{} frame {tick} (warmup {}, {seconds}s limit): {error}",
                    adapter.name, args.warmup
                )
            })?;
        let elapsed = start.elapsed().as_nanos() as u64;
        let after = gpu.scene_draw_stats();
        if matches!(args.scene, Some(Scene::Layers)) && after.color_draws == before.color_draws {
            return Err(format!("Surface Lab did not draw a viewport at tick {tick}").into());
        }
        if tick >= args.warmup && after.color_draws == before.color_draws {
            return Err(format!("Fixture reused the previous 3D frame at tick {tick}").into());
        }
        if require_rr
            && (after.dlss_rr_frames != before.dlss_rr_frames + 1
                || after.path_frames != before.path_frames + 1)
        {
            return Err(
                format!("Expected a path sample and Ray Reconstruction at tick {tick}").into(),
            );
        }
        if require_rr && after.history_frames - before.history_frames != u64::from(tick != 0) {
            return Err(format!("Unexpected reconstruction history reset at tick {tick}").into());
        }
        if before.ray_frames > 0 && after.ray_frames == before.ray_frames {
            return Err(format!("Expected a ray pass at tick {tick}").into());
        }
        if tick == 0 {
            cold = elapsed;
        }
        if tick >= args.warmup {
            times.push(elapsed);
        }
        // Exclude diagnostics and readback from the completion interval.
        let snapshot = gpu.gpu_report();
        if let Some(memory) = snapshot["memory"].as_object() {
            for (key, item) in memory {
                if let Some(value) = item.as_u64() {
                    let counter = peaks.entry(key.clone()).or_insert(json!(0));
                    *counter = json!(counter.as_u64().unwrap_or_default().max(value));
                }
            }
        }
    }
    let path = args.output.as_ref().ok_or("Missing GPU output path")?;
    let report = gpu.gpu_report();
    if report["scene"]["color_draws"].as_u64().unwrap_or_default() == 0 {
        return Err("No 3D draws were observed".into());
    }
    let rgba = gpu_readback::read_texture(gpu, &target)?;
    std::fs::create_dir(path)?;
    std::fs::write(path.join("frame.rgba"), &rgba)?;
    Snapshot {
        width,
        height,
        rgba,
        layout: ui.layout().clone(),
    }
    .save_png(path.join("frame.png"))?;
    Ok(
        json!({"schema":1,"device":report,"output":[width,height],"warmup":args.warmup,
        "cold_ns":cold,"sample_ns":times,"peak_bytes":peaks}),
    )
}

fn run(args: Args) -> Result<Value> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let selection = GpuSelection::from_env()?;
    if args.list {
        let adapters = pollster::block_on(selection.enumerate(&instance));
        return Ok(
            json!({"schema":1,"adapters":adapters.iter().enumerate().map(|(idx,a)|json!({"index":idx,"adapter":a.json()})).collect::<Vec<_>>()}),
        );
    }
    let mut gpu = pollster::block_on(Renderer::new(instance, None))?;
    let Some(scene) = args.scene else {
        let enabled = gpu
            .device
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        if enabled
            && !matches!(
                selection.require,
                xrack_renderer_wgpu::GpuRequirement::Query
                    | xrack_renderer_wgpu::GpuRequirement::Dedicated
            )
        {
            gpu.verify_ray_query()?;
        }
        return Ok(json!({"schema":1,"device":gpu.gpu_report(),"verified_hit_miss":enabled}));
    };
    macro_rules! exercise {
        ($ty:path,$size:expr,$setter:ident,$value:expr) => {{
            let app = <$ty>::new();
            benchmark(
                &mut gpu,
                app,
                $size,
                |window, tick| window.$setter(($value)(tick)),
                &args,
            )
        }};
    }
    match scene {
        Scene::Shadow => exercise!(
            shadow_atlas_ui::ShadowAtlasDemo,
            [408, 352],
            set_point,
            |n: u32| n.is_multiple_of(2)
        ),
        Scene::Reflection => exercise!(
            screen_reflections_ui::ScreenReflectionsDemo,
            [600, 394],
            set_offset,
            |n: u32| -1.5 + f64::from(n % 60) * 0.05
        ),
        Scene::Indirect => {
            let mut app = screen_indirect_ui::ScreenIndirectDemo::new();
            app.set_trace_rays(matches!(
                std::env::var("XRACK_RAY_TRACING").as_deref(),
                Ok("compute" | "auto" | "1" | "query")
            ));
            benchmark(
                &mut gpu,
                app,
                [600, 394],
                |window, n| window.set_ambient_level(0.28 + f64::from(n % 16) * 0.005),
                &args,
            )
        }
        Scene::Layers => benchmark(
            &mut gpu,
            Layers::new(),
            Layers::SIZE,
            Layers::advance,
            &args,
        ),
        Scene::Study => {
            let mut app = material_study_ui::MaterialStudy::new();
            app.set_area_light(true);
            // The camera and lighting stay fixed so temporal convergence
            // can be compared separately from dynamic workloads.
            benchmark(&mut gpu, app, [800, 320], |_, _| {}, &args)
        }
        Scene::Lod => exercise!(
            lod_fade_ui::DistanceLodDemo,
            [320, 307],
            set_distance,
            |n: u32| 4.0 + f64::from(n % 32) * 0.25
        ),
    }
}

fn main() -> Result<()> {
    let result = run(Args::parse())?;
    println!("{}", serde_json::to_string(&result)?);
    Ok(())
}
