use super::*;

#[test]
#[ignore = "requires GPU timestamps"]
fn shared_screen_receivers_compare_pixels_and_time() -> Result<()> {
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or_default();
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut engines = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu)?,
    ];
    println!(
        "device={} backend={:?}",
        engines[0].adapter.get_info().name,
        engines[0].device.adapter_info().backend
    );

    let (width, height) = if std::env::var_os("XRACK_TEST_HD").is_some() {
        (1920, 1080)
    } else {
        (1280, 720)
    };
    let mut root = reflective_scene(width, height)?;
    let input = Interaction::default();
    for (i, e) in engines.iter_mut().enumerate() {
        e.set_render_quality(crate::RenderQuality::Native);
        e.scene3d.screen_lighting.force_shared_trace = Some(i == 1);
    }
    for (ms, bounce, ao, scale) in [
        (false, true, 0.5, 0.25),
        (true, true, 0.5, 0.5),
        (true, false, 0., 0.5),
        (false, false, 0.5, 0.5),
    ] {
        root.children_mut()[0].write_inputs([
            ("multisampling", xrack_runtime::PropertyValue::Bool(ms)),
            (
                "ssgi-simulated-bounce-enabled",
                xrack_runtime::PropertyValue::Bool(bounce),
            ),
            ("ssgi-occlusion", xrack_runtime::PropertyValue::Float(ao)),
            ("ssgi-scale", xrack_runtime::PropertyValue::Float(scale)),
        ]);
        let [a, b] = engines
            .each_mut()
            .map(|e| e.snapshot(&root, width, height, 1., &input));
        let (a, b) = (a?.rgba, b?.rgba);
        assert!(a.chunks_exact(4).any(|p| p != &a[..4]));
        let max = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        println!("ms={ms} bounce={bounce} ao={ao} scale={scale} max_delta={max}");
        assert_eq!(max, 0);
    }
    let target = engines[0].device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Screen trace"),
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
    let captures = [
        crate::GpuPassCapture::default(),
        crate::GpuPassCapture::default(),
    ];

    for round in 0..128 {
        camera(&mut root, (round % 32) as f64 * 0.17 - 3., true);
        let first = (round + rotation) % 2;
        for i in [first, 1 - first] {
            let renderer = &mut engines[i];
            let id = round as u64 + 1;
            captures[i].sample(renderer, id, 1);
            let start = Instant::now();
            let (_, image) = renderer.draw_offscreen(&root, &target, 1., &input)?;
            let queued = Instant::now();
            renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
            let completed = Instant::now();
            renderer.poll_viewport_gpu_timing();
            let rows = captures[i].intervals(id);
            let span = |all: bool| -> Result<u64> {
                let selected = rows
                    .iter()
                    .filter(|r| all || r.1.to_lowercase().ends_with(" trace"));
                let a = selected
                    .clone()
                    .map(|r| r.2)
                    .min()
                    .ok_or("missing timing")?;
                Ok(selected.map(|r| r.3).max().unwrap() - a)
            };
            let count = rows
                .iter()
                .filter(|r| r.1.to_lowercase().ends_with(" trace"))
                .count();
            assert_eq!(count, [2, 1][i], "{rows:?}");
            println!(
                "screen,{round},{i},{},{},{},{},{count}",
                (queued - start).as_nanos(),
                (completed - start).as_nanos(),
                span(true)?,
                span(false)?
            );
            drop(image);
        }
    }
    let e = &mut engines[1];
    e.scene3d.screen_lighting.force_shared_trace = None;
    // Exercise a cold renderer so scheduling, prewarm and cache reuse are
    // visible independently from the two fixed benchmark arms.
    let mut trace = crate::rdg::FrameHistory::new(24);
    let mut cold = setup()?;
    cold.set_render_quality(crate::RenderQuality::Native);
    for i in 0..24 {
        camera(&mut root, i as f64 * 0.19, true);
        root.children_mut()[0].write_input("ssgi-simulated-bounce-enabled", i % 3 == 0);
        trace.record(&mut cold, |renderer| {
            renderer.snapshot(&root, width, height, 1., &input)
        })?;
    }
    cold.device.poll(wgpu::PollType::wait_indefinitely())?;
    trace.poll(&mut cold);
    let coverage = cold.screen_pipeline_coverage();
    assert_eq!(
        coverage.draws,
        coverage.cold + coverage.cached + coverage.prewarmed
    );
    assert!(coverage.cached > 0);
    let insights = trace.json();
    assert_eq!(insights["frames"].as_array().unwrap().len(), 24);
    let mut alias = false;
    for frame in insights["frames"].as_array().unwrap() {
        let region = frame["graphs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["scope"] == "screen lighting")
            .ok_or("missing lighting plan")?;
        let plan = &region["plan"];
        if plan["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["label"] == "simulate_bounce")
        {
            assert!(plan["allocated_bytes"].as_u64() < plan["logical_bytes"].as_u64());
            alias = true;
        }
    }
    assert!(alias);
    assert!(trace.html().contains("screen lighting"));
    println!("PSO {coverage:?}");
    if let Some(dir) = std::env::var_os("XRACK_FRAME_IR_REPORT") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::write(dir.join("frames.html"), trace.html())?;
        std::fs::write(
            dir.join("frames.json"),
            serde_json::to_vec_pretty(&insights)?,
        )?;
    }
    root.children_mut()[0].write_input("ssgi-simulated-bounce-enabled", false);
    for i in 0..48 {
        camera(&mut root, i as f64 * 0.25, true);
        e.snapshot(&root, width, height, 1., &input)?;
        if let Some(choice) = e
            .specialization_feedback()
            .into_iter()
            .find(|x| x.family == "SSR + GI" && x.settled)
        {
            println!("adaptive {choice:?}");
            return Ok(());
        }
    }
    Err("screen policy did not settle".into())
}

pub(super) fn reflective_scene(width: u32, height: u32) -> Result<Node> {
    lit_scene(width, height, false)
}
pub(super) fn lit_scene(width: u32, height: u32, shadows: bool) -> Result<Node> {
    use xrack_runtime::{
        VecModel,
        scene3d::{SceneGeometryInput, SceneNodeDefinition, model_nodes},
    };
    let mesh = triangle_mesh(true)?;
    let model = model_nodes(&VecModel::from((0usize..120).collect::<Vec<_>>()), |i| {
        SceneNodeDefinition {
            id: format!("face-{i}"),
            casts_shadow: shadows,
            receives_shadow: shadows,
            visible: true,
            opacity: 1.,
            layers: u64::MAX,
            position: [
                (i % 15) as f64 * 0.63 - 4.4,
                (i / 15) as f64 * 0.63 - 2.1,
                (i % 5) as f64 * 0.23,
            ],
            scale: [1.5; 3],
            color: if i % 3 == 0 {
                Color(0x38d5adff)
            } else {
                Color(0xf08020ff)
            },
            instance_count_override: -1,
            lod_bias: 1.,
            camera_lod_bias: 1.,
            instancing_lod_range: [0., -1.],
            instancing_lod_factor: -1.,
            geometry: Some(SceneGeometryInput::Authored(Some(mesh.clone()))),
            ..Default::default()
        }
        .prepare(|_| None, true)
    });
    let mut root = scene(1, false);
    root.children_mut()[0].write_inputs([
        ("model", xrack_runtime::PropertyValue::SceneObjects(model)),
        ("width", Length(width as f64).into()),
        ("height", Length(height as f64).into()),
        (
            "screen-space-reflections",
            xrack_runtime::PropertyValue::Bool(true),
        ),
        (
            "screen-space-global-illumination",
            xrack_runtime::PropertyValue::Bool(true),
        ),
        (
            "ambient-occlusion",
            xrack_runtime::PropertyValue::Bool(true),
        ),
        ("ssgi-steps", xrack_runtime::PropertyValue::Int(10)),
        ("ssgi-rays", xrack_runtime::PropertyValue::Int(4)),
        ("ssr-steps", xrack_runtime::PropertyValue::Int(32)),
        ("ray-tracing", xrack_runtime::PropertyValue::Bool(false)),
        ("cache-rendering", xrack_runtime::PropertyValue::Bool(false)),
        ("shadows", xrack_runtime::PropertyValue::Bool(shadows)),
        (
            "ambient-intensity",
            xrack_runtime::PropertyValue::Float(0.5),
        ),
    ]);
    Ok(root)
}
