use super::*;

#[test]
#[ignore = "requires GPU timestamps"]
fn shared_highlights_compare_pixels_and_time() -> Result<()> {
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
    let mut root = scene(360, false);
    let input = Interaction::default();
    root.children[0].set_properties([
        ("width", Length(width as f64).into()),
        ("height", Length(height as f64).into()),
        ("bloom", Value::Bool(true)),
        ("lens-flare", Value::Bool(true)),
        ("bloom-threshold", Value::Float(0.2)),
        ("lens-flare-threshold", Value::Float(0.2)),
        ("shadows", Value::Bool(false)),
        ("ray-tracing", Value::Bool(false)),
        ("cache-rendering", Value::Bool(false)),
    ]);
    for (i, e) in engines.iter_mut().enumerate() {
        e.set_render_quality(crate::RenderQuality::Native);
        e.scene3d
            .postprocess
            .select_highlights(&e.device, &e.queue, Some(i != 0));
    }
    for (glow, flare) in [(3, 5), (4, 1), (4, 4), (5, 3)] {
        root.children[0].set_properties([
            ("bloom-levels", Value::Int(glow)),
            ("lens-flare-blur-levels", Value::Int(flare)),
        ]);
        let images = engines
            .each_mut()
            .map(|e| e.snapshot(&root, width, height, 1., &input));
        let [a, b] = images;
        let (a, b) = (a?.rgba, b?.rgba);
        assert!(a.chunks_exact(4).any(|p| p != &a[..4]));
        let max = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        println!("glow={glow} flare={flare} max_delta={max}");
        assert_eq!(max, 0);
    }
    let target = engines[0].device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Shared highlights"),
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
                    .filter(|r| all || r.1.to_lowercase().contains("bloom"));
                let a = selected
                    .clone()
                    .map(|r| r.2)
                    .min()
                    .ok_or("missing timing")?;
                Ok(selected.map(|r| r.3).max().unwrap() - a)
            };
            let count = rows
                .iter()
                .filter(|r| r.1.to_lowercase().contains("bloom"))
                .count();
            assert_eq!(count, [14, 11][i], "{rows:?}");
            println!(
                "high,{round},{i},{},{},{},{},{count}",
                (queued - start).as_nanos(),
                (completed - start).as_nanos(),
                span(true)?,
                span(false)?
            );
            drop(image);
        }
    }
    let e = &mut engines[1];
    e.scene3d
        .postprocess
        .select_highlights(&e.device, &e.queue, None);
    for i in 0..48 {
        camera(&mut root, i as f64 * 0.25, true);
        e.snapshot(&root, width, height, 1., &input)?;
        if let Some(choice) = e
            .specialization_feedback()
            .into_iter()
            .find(|x| x.family == "Bloom + flare" && x.settled)
        {
            println!("adaptive {choice:?}");
            return Ok(());
        }
    }
    Err("highlight policy did not settle".into())
}
