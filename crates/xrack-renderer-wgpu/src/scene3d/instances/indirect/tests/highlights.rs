use super::*;

#[test]
#[ignore = "requires GPU timestamps"]
fn shared_highlights_compare_pixels_and_time() -> Result<()> {
    compare_highlights(false)
}

#[test]
#[ignore = "requires GPU timestamps"]
fn shared_highlights_different_thresholds() -> Result<()> {
    compare_highlights(true)
}

fn compare_highlights(paired: bool) -> Result<()> {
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
        (
            "lens-flare-threshold",
            Value::Float(if paired { 0.48 } else { 0.2 }),
        ),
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
    if paired {
        for (w, h, mask, bias, high) in [
            (321, 181, 5, 0.13, true),
            (320, 181, 1, -1., false),
            (333, 174, 63, 0.0, true),
            (width, height, 31, -1., false),
        ] {
            root.children[0].set_properties([
                ("width", Length(w as f64).into()),
                ("height", Length(h as f64).into()),
                ("bloom-level-mask", Value::Int(mask)),
                ("bloom-high-quality", Value::Bool(high)),
                ("lens-flare-bloom-bias", Value::Float(bias)),
                (
                    "bloom-soft-knee",
                    Value::Float(if high { 0.1 } else { 0.5 }),
                ),
                ("bloom-bleed", Value::Float(if high { 0.3 } else { 0.0 })),
                (
                    "bloom-hdr-max",
                    Value::Float(if high { 2.3 } else { 65504.0 }),
                ),
                (
                    "lens-flare-bloom-scale",
                    Value::Float(if high { 1.3 } else { 1.0 }),
                ),
            ]);
            let [a, b] = engines
                .each_mut()
                .map(|e| e.snapshot(&root, w, h, 1., &input));
            let (a, b) = (a?.rgba, b?.rgba);
            let max = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
            println!("size={w}x{h} mask={mask} bias={bias} high={high} max_delta={max}");
            assert_eq!(max, 0);
        }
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
            assert_eq!(count, [14, if paired { 13 } else { 11 }][i], "{rows:?}");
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
    let family = if paired {
        "HDR sample sharing"
    } else {
        "Bloom + flare"
    };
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
            .find(|x| x.family == family && x.settled)
        {
            println!("adaptive {choice:?}");
            return Ok(());
        }
    }
    Err("highlight policy did not settle".into())
}

#[cfg(all(xrg_experiment, xrg_live))]
#[test]
#[ignore = "requires live XRG view tuning and GPU timestamps"]
fn tune_screen_with_highlights() -> Result<()> {
    joint_scene(false)
}

#[cfg(all(xrg_experiment, xrg_live))]
#[test]
#[ignore = "requires live XRG view and workgroup tuning"]
fn tune_screen_with_highlights_and_ao() -> Result<()> {
    joint_scene(true)
}

#[cfg(all(xrg_experiment, xrg_live))]
fn joint_scene(ao: bool) -> Result<()> {
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderer = Renderer::with_device(gpu)?;
    renderer.set_render_quality(crate::RenderQuality::Native);
    let input = Interaction::default();
    let (w, h) = (640, 360);
    let mut root = super::screen::reflective_scene(w, h)?;
    root.children[0].set_properties([
        ("ambient-occlusion", Value::Bool(ao)),
        ("ao-softness", Value::Float(10.)),
        ("ssgi-scale", Value::Float(0.5)),
        ("ssgi-occlusion", Value::Float(if ao { 0. } else { 0.5 })),
        ("bloom", Value::Bool(true)),
        ("lens-flare", Value::Bool(true)),
        ("bloom-threshold", Value::Float(0.2)),
        ("lens-flare-threshold", Value::Float(0.48)),
        ("multisampling", Value::Bool(false)),
    ]);
    let family = if ao {
        "AO + screen lighting + Bloom"
    } else {
        "screen lighting + Bloom"
    };
    let mut history = crate::rdg::FrameHistory::new(120);
    let mut seen = std::collections::BTreeSet::new();
    let mut stable = false;
    let mut trials = std::collections::BTreeSet::new();
    for i in 0..300 {
        camera(&mut root, (i % 32) as f64 * 0.17 - 3., true);
        history.record(&mut renderer, |r| r.snapshot(&root, w, h, 1., &input))?;
        assert!(renderer.specializations.started() <= 1);
        if let Some(selected) = renderer.specializations.joint_trial() {
            trials.insert(selected);
        }
        for f in renderer.specialization_feedback() {
            if f.settled && seen.insert(f.family) {
                println!("frame={i} {f:?}");
            }
        }
        if seen.contains(family) {
            stable = true;
            break;
        }
    }
    history.poll(&mut renderer);
    let data = history.json();
    let mut variants = std::collections::BTreeSet::new();
    for frame in data["frames"].as_array().unwrap() {
        let mut lighting = None;
        let mut shared = None;
        for g in frame["graphs"].as_array().unwrap() {
            let has = |name: &str| {
                g["plan"]["tasks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|t| t["label"] == name)
            };
            if g["scope"] == "screen lighting" {
                assert!(has("trace_shared") || has("trace") && has("trace_indirect"));
                lighting = Some(has("trace_shared"));
            }
            if g["scope"] == "bloom and flare" {
                shared = Some(has("Bloom + flare samples"));
            }
        }
        variants.insert((
            lighting.ok_or("missing trace")?,
            shared.ok_or("missing extract")?,
        ));
    }
    println!("recorded combinations {variants:?}");
    let graphs = data["frames"].as_array().unwrap().last().unwrap()["graphs"]
        .as_array()
        .unwrap();
    assert!(graphs.iter().any(|g| g["scope"] == "screen lighting"));
    let p = &graphs
        .iter()
        .find(|g| g["scope"] == "bloom and flare")
        .ok_or("missing bloom plan")?["plan"];
    assert!(p["allocated_bytes"].as_u64() < p["logical_bytes"].as_u64());
    if let Some(dir) = std::env::var_os("XRACK_FRAME_IR_REPORT") {
        let dir = std::path::PathBuf::from(dir);
        let file = if ao { "ao-frames" } else { "frames" };
        std::fs::write(dir.join(format!("{file}.html")), history.html())?;
        std::fs::write(
            dir.join(format!("{file}.json")),
            serde_json::to_vec_pretty(&data)?,
        )?;
    }
    assert!(
        stable
            && seen.contains("SSR + GI")
            && seen.contains("HDR sample sharing")
            && (!ao || seen.contains("AO workgroup")),
        "{:?}",
        renderer.specialization_feedback()
    );
    println!("measured joint trials {trials:?}");
    assert_eq!(trials.len(), if ao { 8 } else { 4 });
    assert_eq!(variants.len(), 4);
    Ok(())
}
