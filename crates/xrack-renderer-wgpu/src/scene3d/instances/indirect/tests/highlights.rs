use super::*;

#[test]
#[ignore = "requires GPU and screen lighting"]
fn shared_highlight_screen_handoff() -> Result<()> {
    use crate::scene3d::bloom::{TEST_DISJOINT, TEST_PAIRS};
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_DISJOINT.set(false);
            TEST_PAIRS.set(0);
        }
    }
    let _reset = Reset;
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderers = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu)?,
    ];
    for r in &mut renderers {
        r.set_render_quality(crate::RenderQuality::Native);
        r.scene3d.screen_lighting.force_shared_trace = Some(true);
        r.scene3d
            .postprocess
            .select_highlights(&r.device, &r.queue, Some(true));
    }
    let mut root = super::screen::reflective_scene(640, 360)?;
    root.children_mut()[0].write_inputs([
        (
            "ambient-occlusion",
            xrack_runtime::PropertyValue::Bool(false),
        ),
        ("bloom", xrack_runtime::PropertyValue::Bool(true)),
        ("lens-flare", xrack_runtime::PropertyValue::Bool(true)),
        ("bloom-threshold", xrack_runtime::PropertyValue::Float(0.2)),
        (
            "lens-flare-threshold",
            xrack_runtime::PropertyValue::Float(0.48),
        ),
    ]);
    let mut saved = 0;
    for (i, (scale, pairs, ms, retain)) in [
        (0.5, 2, false, false),
        (0.25, 1, false, false),
        (0.5, 0, true, false),
        (0.5, 2, false, true),
        (0.5, 2, false, true),
        (0.5, 2, false, false),
    ]
    .into_iter()
    .enumerate()
    {
        TEST_PAIRS.set(pairs);
        camera(&mut root, i as f64 * 0.3, true);
        root.children_mut()[0].write_inputs([
            ("ssgi-scale", xrack_runtime::PropertyValue::Float(scale)),
            ("ssr-scale", xrack_runtime::PropertyValue::Float(scale)),
            ("multisampling", xrack_runtime::PropertyValue::Bool(ms)),
            (
                "cache-rendering",
                xrack_runtime::PropertyValue::Bool(retain),
            ),
        ]);
        let mut reference = None;
        for (idx, r) in renderers.iter_mut().enumerate() {
            TEST_DISJOINT.set(idx == 0);
            let (image, report) =
                crate::rdg::capture(|| r.snapshot(&root, 640, 360, 1., &Interaction::default()));
            let image = image?.rgba;
            assert!(report.issues.is_empty(), "frame {i}: {:?}", report.issues);
            let trace = &report
                .graphs
                .iter()
                .find(|(n, _)| n == "frame attachments")
                .ok_or("missing frame resources")?
                .1;
            assert!(
                trace
                    .passes
                    .iter()
                    .any(|p| p.name == "XRack 3D HDR resolve" && !p.dependencies.is_empty()),
                "missing HDR dependencies"
            );
            if idx == 0 {
                reference = Some(image);
                continue;
            }
            let before = reference.take().unwrap();
            let delta = image
                .iter()
                .zip(&before)
                .map(|(x, y)| x.abs_diff(*y))
                .max()
                .unwrap();
            assert_eq!(image.len(), before.len());
            assert_eq!(delta, 0);
            let plan = report
                .graphs
                .iter()
                .find(|g| g.0 == "view resources")
                .map(|v| &v.1);
            let bytes = plan.map_or(0, |p| p.baseline_bytes - p.allocated_bytes);
            println!(
                "linked frame={i} scale={scale:?} ms={ms} retained={retain} saved={bytes} delta={delta}"
            );
            saved += bytes;
            if !ms && !retain {
                assert!(
                    report.events.iter().any(|e| e["type"] == "highlight_plans"
                        && e["variants"].as_u64().is_some_and(|n| n > 0)),
                    "missing early highlight alternatives"
                );
                assert!(
                    bytes > 0,
                    "missing shared slots {:?}",
                    report.graphs.iter().map(|r| &r.0).collect::<Vec<_>>()
                );
            }
        }
    }
    assert!(saved >= 921600);
    Ok(())
}

#[test]
#[ignore = "requires GPU timestamps"]
fn shared_highlights_compare_pixels_and_time() -> Result<()> {
    compare_highlights(false, 0)
}

#[test]
#[ignore = "requires GPU timestamps"]
fn shared_highlights_different_thresholds() -> Result<()> {
    compare_highlights(true, 0)
}

#[test]
#[ignore = "requires GPU timestamps"]
fn shared_highlight_outer_mip() -> Result<()> {
    compare_highlights(true, 1)
}
#[test]
#[ignore = "requires GPU timestamps"]
fn shared_highlight_all_mips() -> Result<()> {
    compare_highlights(true, 2)
}

fn compare_highlights(paired: bool, pairs: usize) -> Result<()> {
    use crate::scene3d::bloom::TEST_PAIRS;
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_PAIRS.set(0);
        }
    }
    let _reset = Reset;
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
    root.children_mut()[0].write_inputs([
        ("width", Length(width as f64).into()),
        ("height", Length(height as f64).into()),
        ("bloom", xrack_runtime::PropertyValue::Bool(true)),
        ("lens-flare", xrack_runtime::PropertyValue::Bool(true)),
        ("bloom-threshold", xrack_runtime::PropertyValue::Float(0.2)),
        (
            "lens-flare-threshold",
            xrack_runtime::PropertyValue::Float(if paired { 0.48 } else { 0.2 }),
        ),
        ("shadows", xrack_runtime::PropertyValue::Bool(false)),
        ("ray-tracing", xrack_runtime::PropertyValue::Bool(false)),
        ("cache-rendering", xrack_runtime::PropertyValue::Bool(false)),
    ]);
    for (i, e) in engines.iter_mut().enumerate() {
        e.set_render_quality(crate::RenderQuality::Native);
        e.scene3d
            .postprocess
            .select_highlights(&e.device, &e.queue, Some(i != 0 || pairs > 0));
    }
    for (glow, flare) in [(3, 5), (4, 1), (4, 4), (5, 3)] {
        root.children_mut()[0].write_inputs([
            ("bloom-levels", xrack_runtime::PropertyValue::Int(glow)),
            (
                "lens-flare-blur-levels",
                xrack_runtime::PropertyValue::Int(flare),
            ),
        ]);
        let images = [0usize, 1].map(|i| {
            TEST_PAIRS.set(i * pairs);
            engines[i].snapshot(&root, width, height, 1., &input)
        });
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
            root.children_mut()[0].write_inputs([
                ("width", Length(w as f64).into()),
                ("height", Length(h as f64).into()),
                ("bloom-level-mask", xrack_runtime::PropertyValue::Int(mask)),
                (
                    "bloom-high-quality",
                    xrack_runtime::PropertyValue::Bool(high),
                ),
                (
                    "lens-flare-bloom-bias",
                    xrack_runtime::PropertyValue::Float(bias),
                ),
                (
                    "bloom-soft-knee",
                    xrack_runtime::PropertyValue::Float(if high { 0.1 } else { 0.5 }),
                ),
                (
                    "bloom-bleed",
                    xrack_runtime::PropertyValue::Float(if high { 0.3 } else { 0.0 }),
                ),
                (
                    "bloom-hdr-max",
                    xrack_runtime::PropertyValue::Float(if high { 2.3 } else { 65504.0 }),
                ),
                (
                    "lens-flare-bloom-scale",
                    xrack_runtime::PropertyValue::Float(if high { 1.3 } else { 1.0 }),
                ),
            ]);
            let [a, b] = [0usize, 1].map(|i| {
                TEST_PAIRS.set(i * pairs);
                engines[i].snapshot(&root, w, h, 1., &input)
            });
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
            TEST_PAIRS.set(i * pairs);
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
            let counts = if pairs > 0 {
                [13, 13 - 2 * pairs]
            } else {
                [14, if paired { 13 } else { 11 }]
            };
            assert_eq!(count, counts[i], "{rows:?}");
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
    // Driver compilation can span several draws. Keep the same 48-frame
    // selection budget once a candidate family is resident. A missing
    // program also has a bounded wait and cannot silently pass this test.
    let mut active = 0;
    for i in 0..256 {
        camera(&mut root, (i % 48) as f64 * 0.25, true);
        e.snapshot(&root, width, height, 1., &input)?;
        let Some(choice) = e
            .specialization_feedback()
            .into_iter()
            .find(|x| x.family == family)
        else {
            continue;
        };
        if choice.settled && (choice.kernel_ns.is_some() || choice.frame_ns.is_some()) {
            println!("highlight_frames total={} selected={}", i + 1, active + 1);
            println!("adaptive {choice:?}");
            return Ok(());
        }
        if !choice.warming {
            active += 1;
            if active >= 48 {
                break;
            }
        }
    }
    Err(format!(
        "highlight policy did not settle in {active} active frames: {:?}",
        e.specialization_feedback()
    )
    .into())
}

#[cfg(xrg_live)]
#[test]
#[ignore = "requires live XRG view tuning and GPU timestamps"]
fn tune_screen_with_highlights() -> Result<()> {
    joint_scene(false)
}

#[cfg(xrg_live)]
#[test]
#[ignore = "requires live XRG view and workgroup tuning"]
fn tune_screen_with_highlights_and_ao() -> Result<()> {
    joint_scene(true)
}

#[cfg(xrg_live)]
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
    root.children_mut()[0].write_inputs([
        ("ambient-occlusion", xrack_runtime::PropertyValue::Bool(ao)),
        ("ao-softness", xrack_runtime::PropertyValue::Float(10.)),
        ("ssgi-scale", xrack_runtime::PropertyValue::Float(0.5)),
        (
            "ssgi-occlusion",
            xrack_runtime::PropertyValue::Float(if ao { 0. } else { 0.5 }),
        ),
        ("bloom", xrack_runtime::PropertyValue::Bool(true)),
        ("lens-flare", xrack_runtime::PropertyValue::Bool(true)),
        ("bloom-threshold", xrack_runtime::PropertyValue::Float(0.2)),
        (
            "lens-flare-threshold",
            xrack_runtime::PropertyValue::Float(0.48),
        ),
        ("multisampling", xrack_runtime::PropertyValue::Bool(false)),
    ]);
    let family = if ao {
        "AO + screen lighting + Bloom"
    } else {
        "screen lighting + Bloom"
    };
    let mut history = crate::rdg::FrameHistory::new(256);
    let mut seen = std::collections::BTreeSet::new();
    let mut stable = false;
    let mut trials = std::collections::BTreeSet::new();
    let replay = std::env::var_os("XRACK_TEST_REPLAY").is_some();
    for i in 0..if replay { 32 } else { 300 } {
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
        if replay {
            if let Some(choice) = renderer.specializations.joint_replay() {
                let feedback = renderer.specialization_feedback();
                for local in ["SSR + GI", "HDR sample sharing"]
                    .into_iter()
                    .chain(ao.then_some("AO workgroup"))
                {
                    assert!(
                        feedback
                            .iter()
                            .any(|f| f.family == local && f.settled && f.restored)
                    );
                }
                assert!(trials.is_empty());
                println!("replayed {family} on frame {i}: {choice}");
                assert!(
                    history.json()["frames"]
                        .as_array()
                        .unwrap()
                        .last()
                        .is_some_and(|f| f["joint_replay"] == choice)
                );
                return Ok(());
            }
        }
        if seen.contains(family) {
            stable = true;
            break;
        }
    }
    assert!(
        !replay,
        "cached joint decisions were not restored: {:?}",
        renderer.specialization_feedback()
    );
    crate::scene3d::xrs_profile::drain();
    history.poll(&mut renderer);
    let data = history.json();
    let fresh = history.latest().ok_or("missing calibration frame")?;
    let summary = renderer.gpu_report();
    assert!(
        summary["feedback"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    );
    assert_eq!(summary["feedback"], fresh.json()["feedback"]);
    let mut variants = std::collections::BTreeSet::new();
    for frame in data["frames"].as_array().unwrap() {
        assert!(
            frame["issues"].as_array().is_some_and(|v| v.is_empty()),
            "capture {:?}",
            frame["issues"]
        );
        assert_eq!(
            frame["graphs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["scope"] == "ambient occlusion"),
            ao
        );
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
                shared = g["plan"]["tasks"].as_array().map(|v| v.len());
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
    assert!(p["allocated_bytes"].as_u64() <= p["logical_bytes"].as_u64());
    assert!(data["frames"].as_array().unwrap().iter().any(|frame| {
        frame["graphs"].as_array().unwrap().iter().any(|g| {
            g["scope"] == "bloom and flare"
                && g["plan"]["allocated_bytes"].as_u64() < g["plan"]["logical_bytes"].as_u64()
        })
    }));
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
    // Calibration can run a third local choice before comparing the two finalists.
    let both = [9usize, 11, 13]
        .into_iter()
        .filter(|&n| variants.contains(&(false, n)) && variants.contains(&(true, n)))
        .count();
    assert!(both >= 2, "incomplete screen/mip combinations {variants:?}");
    Ok(())
}
#[test]
#[ignore = "requires GPU timestamps"]
fn shared_ao_filter() -> Result<()> {
    use crate::scene3d::occlusion::TEST_BATCH;
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_BATCH.set(None);
        }
    }
    let _reset = Reset;
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut renderers = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu)?,
    ];
    let input = Interaction::default();
    for r in &mut renderers {
        r.set_render_quality(crate::RenderQuality::Native);
    }
    let scene = |w, h| -> Result<Node> {
        let mut root = super::screen::reflective_scene(w, h)?;
        root.children_mut()[0].write_inputs([
            (
                "screen-space-global-illumination",
                xrack_runtime::PropertyValue::Bool(false),
            ),
            (
                "screen-space-reflections",
                xrack_runtime::PropertyValue::Bool(false),
            ),
            ("multisampling", xrack_runtime::PropertyValue::Bool(false)),
            ("ao-softness", xrack_runtime::PropertyValue::Float(10.)),
        ]);
        Ok(root)
    };
    let (w, h) = (641, 359);
    let mut root = scene(w, h)?;
    for (k, (angle, softness, dirty)) in [
        (1., 10., true),
        (1., 10., false),
        (1., 50., false),
        (2., 50., true),
        (2., 0., false),
        (3., 0., false),
        (3., 10., false),
        (4., 10., true),
    ]
    .into_iter()
    .enumerate()
    {
        camera(&mut root, angle, true);
        root.children_mut()[0].write_input("ao-softness", softness);
        let mut images = vec![];
        for (i, r) in renderers.iter_mut().enumerate() {
            TEST_BATCH.set(Some(i == 1));
            let (snapshot, report) = crate::rdg::capture(|| r.snapshot(&root, w, h, 1., &input));
            images.push(snapshot?.rgba);
            assert!(report.issues.is_empty(), "{:?}", report.issues);
            assert_eq!(
                report.graphs.iter().any(|(s, _)| s == "ambient occlusion"),
                i == 1 && dirty,
                "case {k}"
            );
            if i == 1 && dirty {
                let plan = &report
                    .graphs
                    .iter()
                    .find(|(s, _)| s == "frame attachments")
                    .ok_or("no attachments")?
                    .1;
                let ao = plan
                    .passes
                    .iter()
                    .find(|p| p.name.contains("ambient occlusion and softening"))
                    .ok_or("no AO pair")?;
                assert!(!ao.dependencies.is_empty(), "AO missing depth");
                assert!(
                    plan.passes
                        .iter()
                        .any(|p| p.dependencies.contains(&ao.index)),
                    "missing forward AO reader {plan:?}"
                );
            }
        }
        let delta = images[0]
            .iter()
            .zip(&images[1])
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap();
        println!("ao case={k} max_delta={delta}");
        assert_eq!(delta, 0);
    }
    let height = std::env::var("XRACK_AO_HEIGHT")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(720);
    let width = height * 16 / 9;
    let mut root = scene(width, height)?;
    let target = renderers[0]
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("AO recording"),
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
    let turn = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or_default();
    for round in 0..128 {
        camera(&mut root, (round % 32) as f64 * 0.17 - 3., true);
        let first = (round + turn) % 2;
        for i in [first, 1 - first] {
            TEST_BATCH.set(Some(i == 1));
            let r = &mut renderers[i];
            let id = round as u64 + 1;
            captures[i].sample(r, id, 1);
            let start = Instant::now();
            let (_, image) = r.draw_offscreen(&root, &target, 1., &input)?;
            let queued = Instant::now();
            r.device.poll(wgpu::PollType::wait_indefinitely())?;
            let done = Instant::now();
            r.poll_viewport_gpu_timing();
            let rows = captures[i].intervals(id);
            let times = |all: bool| -> Result<(usize, u64)> {
                let stages = rows.iter().filter(|r| {
                    all || r.1.to_lowercase().contains("ambient occlusion")
                        && !r.1.to_lowercase().contains("depth")
                });
                let begin = stages.clone().map(|r| r.2).min().ok_or("no AO interval")?;
                Ok((
                    stages.clone().count(),
                    stages.map(|r| r.3).max().unwrap() - begin,
                ))
            };
            let (count, ao) = times(false)?;
            assert_eq!(count, 2 - i, "{rows:?}");
            println!(
                "ao,{round},{i},{},{},{},{ao},{count}",
                (queued - start).as_nanos(),
                (done - start).as_nanos(),
                times(true)?.1
            );
            drop(image);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires native window handoff"]
fn rdg_forward_view_and_deferred_display_share_the_window_graph() -> Result<()> {
    check_linked_views(false, false, true)
}
#[test]
#[ignore = "requires two native viewports"]
fn rdg_forward_two_viewports_keep_both_display_versions() -> Result<()> {
    check_linked_views(true, false, true)
}

#[test]
#[ignore = "requires a graphics adapter and window worker"]
fn rdg_forward_capture_request_includes_the_actual_window_and_snapshot() -> Result<()> {
    use std::{rc::Rc, time::Duration};
    use xrack_layout::{Size, StackTransitions};
    let mut r = setup()?;
    let (mut root, target) = linked_scene(&r, 640, 360, true, false, true)?;
    root.push_child(Node::new("Rectangle", Some("rdg-inspector".into())));
    let input = Interaction::default();
    let mut shot = crate::rdg::CaptureRequest::next("rdg-inspector");
    r.snapshot(&root, 640, 360, 1., &input)?;
    let frame = shot.take().ok_or("missing snapshot receipt")?;
    assert!(
        frame.graphs.iter().any(|(name, p)| name == "submission"
            && p.passes.iter().any(|s| s.name.ends_with("/Forward")))
    );
    assert!(shot.take().is_none());
    r.set_render_thread(true)?;
    if !r.canvas.renderer().has_render_thread() || !r.supports_window_handoff() {
        return Ok(());
    }
    camera(&mut root, 11., true);
    let layout = Rc::new(r.layout_with_input(&root, Size::new(640., 360.), &input));
    let mut request = crate::rdg::CaptureRequest::next("rdg-inspector");
    r.arm_window_handoff();
    r.arm_window_underlay(&target);
    r.draw_window_prepared(
        &root,
        &layout,
        &target,
        1.,
        &input,
        &StackTransitions::default(),
    )?;
    assert!(request.take().is_none());
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    r.dispatch_window(move |_, _| {
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(30))?;
    let report = request
        .take()
        .ok_or("window worker did not resolve the report")?;
    let json = report.json();
    assert_eq!(json["pending_workers"], 0);
    assert!(
        json["graphs"]
            .as_array()
            .is_some_and(
                |graphs| graphs.iter().any(|g| g["scope"] == "worker/submission"
                    && g["plan"]["tasks"]
                        .as_array()
                        .is_some_and(|tasks| tasks.iter().any(|t| t["order"] == "Stage")))
            )
    );
    report.save_test("editor-request")?;
    Ok(())
}
#[test]
#[ignore = "requires two hardware queues"]
fn rdg_forward_ao_forks_with_the_shadow_raster_and_rejoins_before_shading() -> Result<()> {
    check_scene_queue(false)
}

#[test]
#[ignore = "requires native image placement"]
fn rdg_forward_native_lighting_and_bloom_retire_after_the_last_view() -> Result<()> {
    use crate::rdg::{GraphBudget, QueuePolicy};
    if !crate::viewport_gpu_timing::deferred::available() {
        return Ok(());
    }
    let mut primary = setup()?;
    let mut candidate = setup()?;
    let native = cfg!(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    )) && matches!(
        candidate.device.adapter_info().backend,
        wgpu::Backend::Vulkan | wgpu::Backend::Dx12
    );
    for r in [&mut primary, &mut candidate] {
        r.set_scene_queue_policy(QueuePolicy::Serial);
        r.scene3d.screen_lighting.force_shared_trace = Some(true);
    }
    candidate.set_scene_budget(GraphBudget {
        transient: Some(1),
        ..Default::default()
    });
    let (w, h) = (1280, 720);
    let (mut root, _) = linked_scene(&primary, w, h, true, false, true)?;
    let input = Interaction::default();
    for i in 0..3 {
        camera(&mut root, 2. + i as f64, true);
        let original = primary.snapshot(&root, w, h, 1., &input)?;
        let (result, report) = crate::rdg::capture(|| candidate.snapshot(&root, w, h, 1., &input));
        let image = result?;
        candidate.device.poll(wgpu::PollType::wait_indefinitely())?;
        let m = candidate.scene_memory();
        println!(
            "scene heap {i} {:?} {m:?}",
            candidate.device.adapter_info().backend
        );
        if i == 0 {
            report.save_test("scene-heap")?;
        }
        if i == 2 {
            report.save_test("scene-heap-reused")?;
        }
        assert!(
            original.rgba == image.rgba,
            "new scene owner changed pixels in frame {i}"
        );
        assert!(report.issues.is_empty(), "{:?}", report.issues);
        assert!(m.over_target > 0, "mandatory work must be reported");
        if native {
            assert!(
                m.native_bytes > 0 && m.switches > 0 && m.native_bytes < m.native_separate,
                "{m:?}"
            );
            assert!(m.native_payload <= m.image_bytes);
            assert!(m.native_bytes < m.native_payload);
            let original_bytes = primary.scene_memory().primary();
            assert!(
                m.shared_between_views > 0 && m.primary() < original_bytes,
                "ordinary={original_bytes}, placed={m:?}"
            );
            assert_eq!(candidate.compute.heap_cache_stats().in_flight, 0);
            if i > 0 {
                assert!(m.recycled_bytes > 0);
            }
        }
    }
    candidate.set_scene_budget(GraphBudget::default());
    let a = primary.snapshot(&root, w, h, 1., &input)?;
    let b = candidate.snapshot(&root, w, h, 1., &input)?;
    assert!(a.rgba == b.rgba);
    assert_eq!(candidate.scene_memory().native_bytes, 0);
    Ok(())
}

#[test]
#[ignore = "requires a hardware graphics adapter"]
fn rdg_forward_budget_reserves_the_frame_before_a_queue_fork() -> Result<()> {
    use crate::rdg::{GraphBudget, QueuePolicy};
    if !crate::viewport_gpu_timing::deferred::available() {
        return Ok(());
    }
    let mut primary = setup()?;
    primary.set_scene_queue_policy(QueuePolicy::Serial);
    let (root, _) = linked_scene(&primary, 640, 360, true, false, true)?;
    let draw = |r: &mut Renderer| r.snapshot(&root, 640, 360, 1., &Interaction::default());
    let expected = draw(&mut primary)?;
    let baseline = primary.scene_memory();
    assert!(
        baseline.image_bytes > 0 && baseline.frame_input_bytes > 0 && baseline.history_bytes > 0,
        "{baseline:?}"
    );
    for budget in [
        GraphBudget {
            total: Some(baseline.primary() + 4),
            ..Default::default()
        },
        GraphBudget {
            transfer: Some(4),
            ..Default::default()
        },
    ] {
        // Reusing a clean AO history removes the dispatch from the next
        // frame. Exercise both limits with the same initially dirty input.
        let mut candidate = setup()?;
        candidate.set_scene_queue_policy(QueuePolicy::Overlap);
        candidate.set_scene_budget(budget);
        let (image, report) = crate::rdg::capture(|| draw(&mut candidate));
        assert!(
            image?.rgba == expected.rgba,
            "storage pressure changed output"
        );
        let memory = candidate.scene_memory();
        assert_eq!(memory.compute_bytes, 0);
        assert_eq!(candidate.scene_queue_stats().independent, 0);
        if candidate.compute.independent() {
            assert!(
                memory.limited > 0,
                "{memory:?} {:?}",
                candidate.scene_queue_stats()
            );
        }
        assert!(report.events.iter().any(|e| e["type"] == "scene_memory"));
    }
    Ok(())
}

#[test]
#[ignore = "requires native window handoff"]
fn rdg_forward_memory_worker_tracks_two_views_and_the_compute_budget() -> Result<()> {
    use crate::rdg::{GraphBudget, QueuePolicy};
    use std::{rc::Rc, time::Duration};
    use xrack_layout::{Size, StackTransitions};
    if !crate::viewport_gpu_timing::deferred::available() {
        return Ok(());
    }
    let mut r = setup()?;
    r.set_render_thread(true)?;
    if !r.canvas.renderer().has_render_thread() || !r.supports_window_handoff() {
        return Ok(());
    }
    let mut reference = setup()?;
    for renderer in [&mut r, &mut reference] {
        renderer.scene3d.screen_lighting.force_shared_trace = Some(true);
        renderer.set_lod_timing_enabled(false);
    }
    reference.set_scene_queue_policy(QueuePolicy::Serial);
    r.set_scene_queue_policy(QueuePolicy::Overlap);
    let input = Interaction::default();
    let (w, h) = (1280, 720);
    let (mut root, target) = linked_scene(&r, w, h, true, false, true)?;
    for index in 0..3 {
        let lights = super::compiler::scene_lights_at(19. + index as f64);
        for view in &mut root.children_mut()[..2] {
            view.write_input("lights", lights.clone());
            view.write_input("camera-yaw", index as f64 * 1.3);
        }
        let layout =
            Rc::new(reference.layout_with_input(&root, Size::new(w as f32, h as f32), &input));
        let expected =
            reference.snapshot_prepared(&root, layout.as_ref().clone(), w, h, 1., &input)?;
        let before = reference.scene_memory();
        let mut budget = GraphBudget::default();
        if index < 2 {
            budget.transient = Some(before.primary().saturating_sub(1024));
            budget.total = Some(if index == 0 {
                before.primary() + 2_000_000
            } else {
                before.primary()
            });
        }
        r.set_scene_budget(budget);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let (submitted, report) = crate::rdg::capture(|| -> Result<()> {
            r.arm_window_handoff();
            r.arm_window_underlay(&target);
            r.draw_window_prepared(
                &root,
                &layout,
                &target,
                1.,
                &input,
                &StackTransitions::default(),
            )?;
            r.dispatch_window(move |_, _| {
                let _ = tx.send(std::thread::current().id());
            });
            Ok(())
        });
        submitted?;
        assert_ne!(
            rx.recv_timeout(Duration::from_secs(30))?,
            std::thread::current().id()
        );
        let pixels = crate::PixelReadback::begin(&r.device, &r.queue, &target).wait(&r.device)?;
        assert!(pixels == expected.rgba, "window heap changed frame {index}");
        assert_eq!(report.pending_workers(), 0);
        let state = r.scene_memory();
        let stats = r.scene_queue_stats();
        println!("memory worker {index} {state:?} {stats:?}");
        if index == 0 {
            report.save_test("worker-heap-queue")?
        }
        if index == 1 {
            report.save_test("worker-heap-limited")?
        }
        if index < 2
            && cfg!(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))
            && matches!(
                r.device.adapter_info().backend,
                wgpu::Backend::Dx12 | wgpu::Backend::Vulkan
            )
        {
            assert!(state.shared_between_views > 0 && state.primary() < before.primary());
            assert_eq!(state.over_target, 0);
            assert!(state.total() <= budget.total.unwrap());
            if r.compute.independent() && index == 1 {
                assert_eq!(stats.independent, 0);
                assert!(state.limited > 0);
            }
        }
        if index == 2 {
            assert_eq!(state.native_bytes, 0);
        }
        assert_eq!(r.compute.heap_cache_stats().in_flight, 0);
    }
    Ok(())
}
#[test]
#[ignore = "requires two hardware queues"]
fn rdg_forward_grid_overlaps_independent_ao_depth() -> Result<()> {
    use crate::scene3d::lighting::TEST_GPU_GRID;
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_GPU_GRID.set(false)
        }
    }
    let _guard = Reset;
    TEST_GPU_GRID.set(true);
    check_scene_queue(true)
}
fn check_scene_queue(grid: bool) -> Result<()> {
    use crate::rdg::QueuePolicy;
    use xrack_layout::Size;
    if !crate::viewport_gpu_timing::deferred::available() {
        return Ok(());
    }
    let mut primary = setup()?;
    let mut candidate = setup()?;
    if !candidate.compute.independent() {
        return Ok(());
    }
    primary.set_scene_queue_policy(QueuePolicy::Serial);
    candidate.set_scene_queue_policy(QueuePolicy::Overlap);
    let (w, h) = (640, 360);
    let (root, _) = linked_scene(&primary, w, h, true, false, true)?;
    let input = Interaction::default();
    let draw = |r: &mut Renderer| {
        let scene = r.layout_with_input(&root, Size::new(w as f32, h as f32), &input);
        r.snapshot_prepared(&root, scene, w, h, 1., &input)
    };
    let reference = draw(&mut primary)?;
    let (image, trace) = crate::rdg::capture(|| draw(&mut candidate));
    let image = image?;
    let events = trace
        .events
        .iter()
        .filter(|e| e["type"] == "scene_queue")
        .collect::<Vec<_>>();
    let stats = candidate.scene_queue_stats();
    println!(
        "scene queues {:?} {stats:?} {events:?}",
        candidate.device.adapter_info().backend
    );
    assert_eq!(primary.scene_queue_stats().independent, 0);
    assert!(
        image.rgba == reference.rgba,
        "independent lighting changed output"
    );
    trace.save_test(if grid {
        "scene-cluster-queue"
    } else {
        "scene-ambient-queue"
    })?;
    assert!(trace.issues.is_empty(), "{:?}", trace.issues);
    assert!(
        stats.independent > 0,
        "expected an independent lighting fork: {stats:?} {events:?}"
    );
    let fork = events
        .iter()
        .find(|v| {
            v["independent"] == true
                && v["producer"]
                    == if grid {
                        "light clustering"
                    } else {
                        "ambient occlusion"
                    }
        })
        .ok_or("missing independent run")?;
    let frame = trace
        .graphs
        .iter()
        .find(|(k, _)| k == "submission")
        .ok_or("no linked submission")?;
    let producer = fork["compute"][0].as_u64().ok_or("missing producer")? as usize;
    let consumer = fork["consumer"].as_u64().ok_or("missing reader")? as usize;
    assert!(
        frame
            .1
            .passes
            .iter()
            .any(|p| p.index == producer && p.on_compute)
    );
    assert!(
        frame
            .1
            .passes
            .iter()
            .any(|p| p.index == consumer && p.waits.contains(&producer))
    );
    Ok(())
}
#[test]
#[ignore = "requires a GPU window"]
fn rdg_forward_direct_color_and_tone_map_without_screen_lighting() -> Result<()> {
    check_linked_views(false, true, false)?;
    check_linked_views(false, true, true)
}

#[test]
#[ignore = "requires native compute and graphics"]
fn rdg_forward_triangle_visibility_overlaps_the_depth_branch() -> Result<()> {
    use crate::{
        RenderFeature, gpu_world::TrianglePath, rdg::QueuePolicy, register_render_feature,
    };
    if !crate::viewport_gpu_timing::deferred::available() {
        return Ok(());
    }
    let mut candidate = setup()?;
    if !candidate.compute.independent() {
        return Ok(());
    }
    let _reg = register_render_feature(
        "rdg/triangle-queue",
        RenderFeature::geometry_group(TrianglePath::Hybrid, false),
    )?;
    let (mut root, _) = linked_scene(&candidate, 640, 360, false, false, true)?;
    root.children_mut()[0].write_inputs([
        (
            "render-extensions",
            xrack_runtime::PropertyValue::StringList(std::rc::Rc::new(vec![
                "rdg/triangle-queue".into(),
            ])),
        ),
        ("model", single_triangle()?),
        ("frustum-culling", xrack_runtime::PropertyValue::Bool(false)),
        ("ray-tracing", xrack_runtime::PropertyValue::Bool(false)),
    ]);
    let mut reference = setup()?;
    candidate.set_scene_queue_policy(QueuePolicy::Overlap);
    reference.set_scene_queue_policy(QueuePolicy::Serial);
    let input = Interaction::default();
    let expected = reference.snapshot(&root, 640, 360, 1., &input)?;
    let (result, trace) = crate::rdg::capture(|| candidate.snapshot(&root, 640, 360, 1., &input));
    let image = result?;
    let stats = candidate.scene_draw_stats();
    let queues = trace
        .events
        .iter()
        .filter(|e| e["type"] == "scene_queue")
        .collect::<Vec<_>>();
    println!(
        "visibility tests={} queues={queues:?}",
        stats.gpu_triangle_tests
    );
    trace.save_test("scene-visibility-queue")?;
    assert!(stats.gpu_triangle_tests > 0);
    assert!(
        image.rgba == expected.rgba,
        "visibility changed color output"
    );
    assert!(
        queues
            .iter()
            .any(|e| e["producer"] == "triangle visibility" && e["independent"] == true),
        "{queues:?}"
    );
    assert!(trace.issues.is_empty(), "{:?}", trace.issues);
    Ok(())
}
fn linked_scene(
    r: &Renderer,
    w: u32,
    h: u32,
    pair: bool,
    plain: bool,
    hdr: bool,
) -> Result<(Node, wgpu::Texture)> {
    let target = r.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("RDG deferred view"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
    });
    let mut root = super::screen::lit_scene(w, h, true)?;
    root.children_mut()[0].write_inputs([
        ("lights", super::compiler::scene_lights()),
        ("shadow-map-size", xrack_runtime::PropertyValue::Int(512)),
        ("scene-hdr", xrack_runtime::PropertyValue::Bool(true)),
        ("ssgi-occlusion", xrack_runtime::PropertyValue::Float(0.)),
        ("ao-softness", xrack_runtime::PropertyValue::Float(10.)),
        (
            "scene-brightness",
            xrack_runtime::PropertyValue::Float(0.86),
        ),
        ("scene-exposure", xrack_runtime::PropertyValue::Float(1.15)),
        ("bloom", xrack_runtime::PropertyValue::Bool(true)),
        ("lens-flare", xrack_runtime::PropertyValue::Bool(false)),
        ("fxaa", xrack_runtime::PropertyValue::Bool(false)),
        ("multisampling", xrack_runtime::PropertyValue::Bool(false)),
    ]);
    if plain {
        root.children_mut()[0].write_inputs([
            (
                "screen-space-reflections",
                xrack_runtime::PropertyValue::Bool(false),
            ),
            (
                "screen-space-global-illumination",
                xrack_runtime::PropertyValue::Bool(false),
            ),
            ("scene-hdr", xrack_runtime::PropertyValue::Bool(hdr)),
            (
                "scene-brightness",
                xrack_runtime::PropertyValue::Float(if hdr { 0.9 } else { 1. }),
            ),
            ("scene-exposure", xrack_runtime::PropertyValue::Float(1.)),
            ("bloom", xrack_runtime::PropertyValue::Bool(false)),
        ]);
    }
    if pair {
        root.children_mut()[0].write_input("width", Length(w as f64 * 0.5));
        let mut second = root.children[0].clone();
        second.write_input("x", Length(w as f64 * 0.5));
        second.write_input("camera-yaw", -8.);
        second.write_input("scene-exposure", 0.85);
        root.push_child(second);
    }
    let mut overlay = Node::new("Rectangle", None);
    overlay.write_input("width", Length(48.));
    overlay.write_input("height", Length(32.));
    overlay.write_input("color", Color(0x4070d0ff));
    root.push_child(overlay);
    camera(&mut root, 2., true);

    Ok((root, target))
}

/// Compare the same two animated viewports with and without scene packet
/// recording. Each arm owns its history. Alternate order every pair and
/// drain the device after each submission so work cannot leak into a peer.
#[test]
#[ignore = "manual paired window benchmark"]
fn rdg_benchmark_scene_recording() -> Result<()> {
    use crate::rdg::QueuePolicy;
    use crate::viewport_gpu_timing::deferred;
    use std::{rc::Rc, time::Duration};
    use xrack_layout::{Size, StackTransitions};
    if !deferred::available() {
        return Err("scene recording is disabled".into());
    }
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut arms = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu)?,
    ];
    for r in &mut arms {
        r.set_render_quality(crate::RenderQuality::Native);
        r.set_render_thread(true)?;
        if !r.canvas.renderer().has_render_thread() || !r.supports_window_handoff() {
            return Err("window handoff unavailable".into());
        }
        r.set_lod_timing_enabled(false);
        r.scene3d.screen_lighting.force_shared_trace = Some(true);
    }
    let samples = [
        crate::GpuPassCapture::default(),
        crate::GpuPassCapture::default(),
    ];
    let (w, h) = (1280, 720);
    let (mut root, target) = linked_scene(&arms[0], w, h, true, false, true)?;
    let choice = std::env::var("XRACK_RDG_SCENE_TRIAL").ok();
    let verify_all = std::env::var_os("XRACK_RDG_VERIFY_FRAMES").is_some();
    let policies = match choice.as_deref() {
        None => None,
        Some("control") => Some(QueuePolicy::Serial),
        Some("auto") => Some(QueuePolicy::Auto),
        Some("compute") => Some(QueuePolicy::Overlap),
        Some("graphics") => Some(QueuePolicy::GraphicsFirst),
        _ => return Err("unsupported scene queue trial".into()),
    };
    let motion = policies.map(|policy| {
        arms[0].set_scene_queue_policy(QueuePolicy::Serial);
        arms[1].set_scene_queue_policy(policy);
        for view in &mut root.children_mut()[..2] {
            view.write_inputs([
                ("shadows", xrack_runtime::PropertyValue::Bool(true)),
                (
                    "ambient-occlusion",
                    xrack_runtime::PropertyValue::Bool(true),
                ),
                ("shadow-map-size", xrack_runtime::PropertyValue::Int(1024)),
                ("ao-sample-rate", xrack_runtime::PropertyValue::Int(4)),
                ("cache-rendering", xrack_runtime::PropertyValue::Bool(false)),
                ("ray-tracing", xrack_runtime::PropertyValue::Bool(false)),
            ]);
        }
        moving_ao_scene(w, h).1
    });
    let pairs = std::env::var("XRACK_RDG_SCENE_PAIRS")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(48)
        .clamp(8, 1024);
    let input = Interaction::default();
    let stack = StackTransitions::default();
    let warmup = if policies == Some(QueuePolicy::Auto) {
        96
    } else {
        12
    };
    for timed in [false, true] {
        let mut observations = vec![];
        let mut rows = Vec::with_capacity(pairs);
        let mut misses = 0;
        let mut verified = 0;
        for i in 0..warmup + pairs {
            let id = (i + 1) as u64;
            camera(&mut root, (i % 12) as f64 * 0.4 + 1.0, true);
            if let Some(models) = &motion {
                let lights = super::compiler::scene_lights_at(5.0 + (i % 128) as f64 * 0.27);
                for view in &mut root.children_mut()[..2] {
                    view.write_input("model", models[i % 2].clone());
                    view.write_input("lights", lights.clone());
                }
            }
            root.children_mut()[1].write_input("camera-yaw", -8. - (i % 12) as f64 * 0.35);
            let layout =
                Rc::new(arms[0].layout_with_input(&root, Size::new(w as f32, h as f32), &input));
            let mut pair = [[0u64; 5]; 2];
            let mut pixels: Option<Vec<u8>> = None;
            for arm in [i % 2, 1 - i % 2] {
                let r = &mut arms[arm];
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                samples[arm].sample(r, id, u64::from(timed));
                let mut draw = || {
                    r.arm_window_handoff();
                    r.arm_window_underlay(&target);
                    r.draw_window_prepared(&root, &layout, &target, 1., &input, &stack)
                };
                let start = Instant::now();
                if arm == 0 && policies.is_none() {
                    deferred::inline(draw)?;
                } else {
                    draw()?;
                }
                let ready = Instant::now();
                if i == warmup - 1 {
                    let plan = r
                        .pending_window_graph()
                        .ok_or("scene benchmark has no compiled graph")?;
                    let stages = plan
                        .passes
                        .iter()
                        .filter(|p| p.name.ends_with("/Forward"))
                        .collect::<Vec<_>>();
                    if stages.len() != 2
                        || stages
                            .iter()
                            .any(|p| p.recorded != (arm == 0 && policies.is_none()))
                    {
                        return Err(
                            "scene benchmark did not apply the requested recording path".into()
                        );
                    }
                }
                r.dispatch_window(move |a, b| {
                    let _ = tx.send((a, b));
                });
                let (a, b) = rx.recv_timeout(Duration::from_secs(30))?;
                r.device.poll(wgpu::PollType::wait_indefinitely())?;
                let done = Instant::now();
                r.poll_viewport_gpu_timing();
                let intervals = samples[arm].intervals(id);
                let first = intervals.iter().map(|p| p.2).min().unwrap_or(0);
                let last = intervals.iter().map(|p| p.3).max().unwrap_or(0);
                let ns = |dt: Duration| dt.as_nanos() as u64;
                pair[arm] = [
                    ns(ready - start),
                    ns(b - a),
                    ns(b - start),
                    ns(done - start),
                    last - first,
                ];
                if verify_all || i == warmup - 1 || i == warmup || i == warmup + pairs - 1 {
                    let rgba = crate::PixelReadback::begin(&r.device, &r.queue, &target)
                        .wait(&r.device)?;
                    if let Some(previous) = &pixels {
                        if previous != &rgba {
                            let diff = previous
                                .iter()
                                .zip(&rgba)
                                .enumerate()
                                .filter_map(|(at, (a, b))| (a != b).then_some((at, *a, *b)))
                                .collect::<Vec<_>>();
                            return Err(format!(
                                "frame {i}, {} different channels, first {:?}, max {:?}",
                                diff.len(),
                                diff.first(),
                                diff.iter().map(|(_, a, b)| a.abs_diff(*b)).max()
                            )
                            .into());
                        }
                        verified += 1;
                    } else {
                        pixels = Some(rgba);
                    }
                }
            }
            if policies.is_some() {
                let stats = arms[1].scene_queue_stats();
                observations.push(serde_json::json!({
                    "candidates":stats.candidates,"independent":stats.independent,"primary":stats.primary,
                    "rejected":stats.rejected,"bytes":stats.transfer_bytes,"retired":stats.measurements,
                    "medians_ns":stats.last_medians_ns,"winner":format!("{:?}",stats.last_preferred),
                    "sample":stats.last_sample.map(|m|serde_json::json!({
                        "policy":format!("{:?}",m.policy),"gpu_ns":m.gpu_ns,"overlap_ns":m.overlap_ns,
                        "compute_ns":m.compute_ns,"graphics_ns":m.graphics_ns
                    }))
                }));
            }
            if i >= warmup {
                if timed && pair.iter().any(|row| row[4] == 0) {
                    misses += 1;
                } else {
                    rows.push(pair);
                }
            }
        }
        if rows.len() < pairs / 2 {
            return Err(format!("incomplete window timestamps {misses}/{pairs}").into());
        }
        let summaries = [0, 1].map(|arm| {
            (0..5)
                .map(|column| {
                    let mut values = rows.iter().map(|r| r[arm][column]).collect::<Vec<_>>();
                    values.sort_unstable();
                    [50usize, 95].map(|p| values[(p * values.len()).div_ceil(100) - 1])
                })
                .collect::<Vec<_>>()
        });
        println!(
            "SCENE_BENCH {}",
            serde_json::json!({
                "backend":format!("{:?}",arms[0].device.adapter_info().backend),"size":[w,h],
                "device":arms[0].device.adapter_info().name,
                "timed":timed,"pairs":rows.len(),"missing":misses,"verified":verified,"warmup":warmup,
                "fields":["ui","worker","submit","retire","gpu"],"quantiles":[50,95],
                "arms":if let Some(name)=choice.as_deref(){["primary",name]}else{["inline","scene"]},
                "queue":observations,"ns":summaries,"raw_ns":rows
            })
        );
    }
    Ok(())
}

fn check_linked_views(pair: bool, plain: bool, hdr: bool) -> Result<()> {
    use std::rc::Rc;
    use xrack_layout::{Size, StackTransitions};
    let (w, h) = (640, 360);
    let mut r = setup()?;
    let mut direct = setup()?;
    r.set_render_thread(true)?;
    if !r.canvas.renderer().has_render_thread() || !r.supports_window_handoff() {
        return Ok(());
    }
    let (root, target) = linked_scene(&r, w, h, pair, plain, hdr)?;
    let input = Interaction::default();
    let layout = Rc::new(r.layout_with_input(&root, Size::new(w as f32, h as f32), &input));
    let (expected, snapshot) = crate::viewport_gpu_timing::deferred::inline(|| {
        crate::rdg::capture(|| {
            direct.snapshot_prepared(&root, layout.as_ref().clone(), w, h, 1., &input)
        })
    });
    let expected = expected?;
    if pair {
        let offscreen = snapshot
            .graphs
            .iter()
            .rev()
            .find(|(k, _)| k == "planned submission")
            .map(|(_, v)| v)
            .ok_or("missing snapshot plan")?;
        let names = offscreen
            .passes
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>();
        println!("linked snapshot {names:?}");
        assert_eq!(
            names
                .iter()
                .filter(|name| name.ends_with("/Forward"))
                .count(),
            2
        );
        let paints = offscreen
            .passes
            .iter()
            .filter(|p| p.name.ends_with("/recorded display"))
            .map(|p| p.index)
            .collect::<Vec<_>>();
        assert_eq!(paints.len(), 2);
        let canvas = offscreen
            .passes
            .iter()
            .find(|p| p.name == "Canvas")
            .ok_or("missing snapshot draw")?;
        assert!(paints.iter().all(|id| canvas.dependencies.contains(id)));
        let copy = offscreen
            .passes
            .iter()
            .find(|p| p.name == "Readback")
            .ok_or("missing snapshot copy")?;
        assert!(copy.dependencies.contains(&canvas.index));
        assert!(
            copy.barriers
                .iter()
                .any(|b| b.to == crate::rdg::Access::CopySrc)
        );
        assert!(
            offscreen
                .resources
                .iter()
                .flatten()
                .any(|l| l.name == "snapshot pixels" && l.bytes == u64::from(w * h * 4))
        );
        snapshot.save_test("offscreen-views")?;
        if crate::viewport_gpu_timing::deferred::available() {
            let mut deferred_renderer = setup()?;
            let (other, trace) = crate::rdg::capture(|| {
                deferred_renderer.snapshot_prepared(
                    &root,
                    layout.as_ref().clone(),
                    w,
                    h,
                    1.,
                    &input,
                )
            });
            let other = other?;
            assert!(
                other.rgba == expected.rgba,
                "late offscreen recording changed pixels"
            );
            let compiled = trace
                .graphs
                .iter()
                .rev()
                .find(|(k, _)| k == "planned submission")
                .ok_or("missing deferred snapshot")?;
            assert_eq!(
                compiled
                    .1
                    .passes
                    .iter()
                    .filter(|p| p.name.ends_with("/Forward") && !p.recorded)
                    .count(),
                2
            );
            assert_eq!(
                compiled
                    .1
                    .passes
                    .iter()
                    .filter(|p| p.name.ends_with("/display transform") && !p.recorded)
                    .count(),
                2
            );
            let recording = trace
                .events
                .iter()
                .find(|e| e["mode"] == "window scene")
                .ok_or("missing packet trace")?;
            assert!(recording["offset_ns"].is_u64());
            let observed = recording["spans"]
                .as_array()
                .ok_or("missing packet spans")?;
            for view in ["view 1", "view 2"] {
                let lookup = |stage: &str| {
                    compiled
                        .1
                        .passes
                        .iter()
                        .find(|p| p.name == format!("{view}/{stage}"))
                        .ok_or_else(|| format!("missing {view}/{stage}"))
                };
                let depth = lookup("Depth")?;
                let ao = lookup("Evaluate")?;
                let filter = lookup("Soften")?;
                let shadow = lookup("Shadow")?;
                let forward = lookup("Forward")?;
                assert!(ao.dependencies.contains(&depth.index));
                assert!(filter.dependencies.contains(&ao.index));
                assert!(forward.dependencies.contains(&filter.index));
                assert!(forward.dependencies.contains(&shadow.index));
                if !shadow.recorded {
                    // Logical IDs retain declaration order. Compare the executed
                    // sequence to the physical packets, including a shared AO pair.
                    let ids = [
                        depth.index,
                        ao.index,
                        filter.index,
                        shadow.index,
                        forward.index,
                    ];
                    let logical = compiled
                        .1
                        .passes
                        .iter()
                        .filter_map(|p| ids.contains(&p.index).then_some(p.index))
                        .collect::<Vec<_>>();
                    let physical = observed
                        .iter()
                        .flat_map(|s| s["tasks"].as_array().into_iter().flatten())
                        .filter_map(|id| id.as_u64().map(|n| n as usize))
                        .filter(|i| ids.contains(i))
                        .collect::<Vec<_>>();
                    assert_eq!(physical, logical);
                    if logical.windows(2).any(|p| p[0] > p[1]) {
                        assert!(trace.events.iter().any(|e| e["type"] == "scene_recording"
                            && e["swaps"].as_array().is_some_and(|v| !v.is_empty())));
                    }
                }
                let parameters = compiled
                    .1
                    .resources
                    .iter()
                    .flatten()
                    .find(|r| r.name == format!("{view}/AO parameters"))
                    .ok_or("unbound AO parameters")?;
                for pass in [ao, filter] {
                    assert!(
                        pass.uses
                            .contains(&parameters.resource().all(crate::rdg::Access::Uniform))
                    );
                    assert!(!pass.recorded);
                    assert!(observed.iter().any(|span| {
                        span["tasks"]
                            .as_array()
                            .is_some_and(|ids| ids.iter().any(|id| id == pass.index))
                    }));
                }
            }
            for p in compiled.1.passes.iter().filter(|p| {
                p.name.ends_with("/Forward")
                    || p.name.ends_with("/display transform")
                    || p.name.contains("/Bloom ")
            }) {
                assert!(!p.recorded, "unexpected early recording for {}", p.name);
                assert_eq!(
                    observed
                        .iter()
                        .filter(|s| {
                            s["tasks"]
                                .as_array()
                                .is_some_and(|ids| ids.iter().any(|id| id == p.index))
                        })
                        .count(),
                    1,
                    "each logical pass must belong to one packet: {}",
                    p.name
                );
            }
            trace.save_test("offscreen-deferred")?;
        }
    }
    r.arm_window_handoff();
    r.arm_window_underlay(&target);
    r.draw_window_prepared(
        &root,
        &layout,
        &target,
        1.,
        &input,
        &StackTransitions::default(),
    )?;
    let graph = r.pending_window_graph().ok_or("missing pending graph")?;
    let (_, report) = crate::rdg::capture(|| crate::rdg::observe("planned submission", graph));
    report.save_test(if plain {
        if hdr { "plain-hdr" } else { "plain-color" }
    } else if pair {
        "two-views"
    } else {
        "window-plan"
    })?;
    let names = graph
        .passes
        .iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>();
    println!(
        "linked window {:?} {names:?}",
        r.device.adapter_info().backend
    );
    let index = |label: &str| {
        names
            .iter()
            .position(|&n| n == label)
            .ok_or_else(|| format!("missing {label}"))
    };
    let deferred = crate::rdg::adaptive() && std::env::var("XRACK_RDG_SCENE").as_deref() != Ok("0");
    if plain {
        let forward = graph
            .passes
            .iter()
            .find(|p| p.name.ends_with("/Forward"))
            .ok_or("no direct forward producer")?;
        assert_eq!(forward.recorded, !deferred);
        let canvas = &graph.passes[index("Canvas")?];
        if hdr {
            let transform = &graph.passes[index("display transform")?];
            assert!(transform.dependencies.contains(&forward.index));
            assert!(canvas.dependencies.contains(&transform.index));
        } else {
            assert!(canvas.dependencies.contains(&forward.index));
            assert!(!names.contains(&"display transform"));
        }
        assert!(!names.iter().any(|v| v.contains("trace_shared")));
    } else {
        let display = index("display transform")?;
        let first_filter = index("view/Bloom extract")?;
        let last_filter = graph.passes[..display]
            .iter()
            .rfind(|p| p.name == "view/Bloom expand")
            .ok_or("missing final glow producer")?;
        assert!(
            graph.passes[display]
                .dependencies
                .contains(&last_filter.index)
        );
        assert_eq!(graph.passes[index("view/composite")?].recorded, !deferred);
        assert_eq!(graph.passes[index("view/Forward")?].recorded, !deferred);
        let previous = if deferred {
            "view 1/display transform"
        } else {
            "view 1/recorded display"
        };
        assert!(first_filter < display);
        assert!(
            graph.passes[first_filter..display]
                .iter()
                .all(|p| p.name.starts_with("view/Bloom ") && p.recorded != crate::rdg::adaptive())
        );
        if pair {
            let earlier = index(previous)?;
            let earlier_filter = index("view 1/Bloom extract")?;
            assert!(earlier_filter < earlier);
            assert!(
                graph.passes[earlier_filter..=earlier]
                    .iter()
                    .all(|p| p.recorded != deferred)
            );
            assert!(index("view 1/Forward")? < earlier && earlier < index("view/Forward")?);
            assert!(graph.passes[earlier].dependencies.iter().any(|&dep| {
                graph
                    .passes
                    .iter()
                    .any(|p| p.index == dep && p.name.starts_with("view 1/"))
            }));
        }
        let canvas = index("Canvas")?;
        if pair {
            let first = graph.passes[index(previous)?].index;
            assert!(
                graph.passes[canvas].dependencies.contains(&first),
                "the first display is missing from Canvas reads"
            );
        }
        assert!(index("view/Forward")? < display && display < canvas);
        let pass = &graph.passes[display];
        assert!(pass.dependencies.iter().any(|&from| {
            graph
                .passes
                .iter()
                .any(|p| p.index == from && p.name.starts_with("view/"))
        }));
        assert!(graph.passes[canvas].dependencies.contains(&pass.index));
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    r.dispatch_window(move |_, _| {
        let _ = tx.send(());
    });
    rx.recv_timeout(std::time::Duration::from_secs(30))?;
    let actual = crate::PixelReadback::begin(&r.device, &r.queue, &target).wait(&r.device)?;
    assert!(
        actual == expected.rgba,
        "deferred HDR composite differs from the direct image"
    );
    Ok(())
}

struct ResetLightingLease;
impl Drop for ResetLightingLease {
    fn drop(&mut self) {
        crate::scene3d::bloom::TEST_DISJOINT.set(false);
    }
}

fn single_pyramid_fixture(width: u32, height: u32) -> Result<([Renderer; 2], Node)> {
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut pair = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu)?,
    ];
    for r in &mut pair {
        r.set_render_quality(crate::RenderQuality::Native);
        r.scene3d.screen_lighting.force_shared_trace = Some(true);
    }
    let mut root = super::screen::reflective_scene(width, height)?;
    root.children_mut()[0].write_inputs([
        (
            "ambient-occlusion",
            xrack_runtime::PropertyValue::Bool(false),
        ),
        ("bloom", xrack_runtime::PropertyValue::Bool(true)),
        ("lens-flare", xrack_runtime::PropertyValue::Bool(false)),
        ("bloom-threshold", xrack_runtime::PropertyValue::Float(0.12)),
        ("bloom-levels", xrack_runtime::PropertyValue::Int(5)),
        (
            "bloom-high-quality",
            xrack_runtime::PropertyValue::Bool(true),
        ),
    ]);
    Ok((pair, root))
}

#[test]
#[ignore = "requires real screen lighting and Bloom readback"]
fn shared_highlight_single_pyramid_reuses_only_released_view_slots() -> Result<()> {
    use crate::scene3d::bloom::TEST_DISJOINT;
    let _reset = ResetLightingLease;
    let (mut pair, mut root) = single_pyramid_fixture(640, 360)?;
    for (i, (scale, retain, ms, enabled, mask)) in [
        (0.5, false, false, true, 31),
        (0.5, false, false, true, 31),
        (0.5, true, false, true, 31),
        (0.25, true, false, true, 31),
        (0.25, false, false, true, 21),
        (0.5, false, false, false, 31),
        (0.5, false, true, true, 31),
        (0.5, false, false, true, 31),
        (0.5, true, false, true, 31),
        (0.25, false, false, true, 31),
    ]
    .into_iter()
    .enumerate()
    {
        camera(&mut root, i as f64 * 1.3 - 5., true);
        // Retaining the final viewport alone does not require the HDR head.
        // An independently editable exposure does require that lease.
        if i >= 2 {
            root.children_mut()[0].write_input("scene-exposure", 1.05);
        }
        root.children_mut()[0].write_inputs([
            ("ssr-scale", xrack_runtime::PropertyValue::Float(scale)),
            ("ssgi-scale", xrack_runtime::PropertyValue::Float(scale)),
            (
                "screen-space-reflections",
                xrack_runtime::PropertyValue::Bool(enabled),
            ),
            (
                "screen-space-global-illumination",
                xrack_runtime::PropertyValue::Bool(enabled),
            ),
            ("multisampling", xrack_runtime::PropertyValue::Bool(ms)),
            (
                "cache-rendering",
                xrack_runtime::PropertyValue::Bool(retain || i == 1),
            ),
            ("bloom-level-mask", xrack_runtime::PropertyValue::Int(mask)),
        ]);
        let mut reference = None;
        let mut allocations = [0; 2];
        for (index, r) in pair.iter_mut().enumerate() {
            TEST_DISJOINT.set(index == 0);
            let before = r.scene_draw_stats();
            let (result, insight) =
                crate::rdg::capture(|| r.snapshot(&root, 640, 360, 1., &Interaction::default()));
            let pixels = result?.rgba;
            allocations[index] =
                r.scene_draw_stats().bloom_target_allocations - before.bloom_target_allocations;
            assert!(insight.issues.is_empty(), "{:?}", insight.issues);
            if index == 0 {
                reference = Some(pixels);
                continue;
            }
            let before = reference.as_ref().ok_or("no reference")?;
            assert_eq!(pixels.len(), before.len());
            let delta = pixels
                .iter()
                .zip(before)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            assert_eq!(delta, 0, "Bloom pixel mismatch on frame {i}");
            let plan = insight
                .graphs
                .iter()
                .find(|g| g.0 == "lighting and Bloom")
                .map(|g| &g.1);
            let saved = plan.map_or(0, |p| p.baseline_bytes - p.allocated_bytes);
            let actual = insight
                .events
                .iter()
                .find(|e| e["type"] == "handoff" && e["name"] == "Bloom")
                .and_then(|e| e["bytes"].as_u64())
                .unwrap_or(0);
            assert_eq!(saved, actual, "realized handoff differs from plan");
            println!(
                "single Bloom frame={i} scale={scale} cache={retain} msaa={ms} enabled={enabled} allocations={allocations:?} saved={saved} difference={delta}"
            );
            if crate::rdg::adaptive() && !ms {
                if enabled {
                    let held = insight
                        .events
                        .iter()
                        .find(|e| e["type"] == "handoff" && e["name"] == "Bloom")
                        .and_then(|e| e["retained"].as_bool());
                    assert_eq!(held, Some(retain), "frame {i} retention");
                }
                let expected = if !enabled || retain && scale == 0.5 {
                    0
                } else if scale == 0.5 {
                    320 * 180 * 8
                } else {
                    160 * 90 * 8
                };
                assert_eq!(saved, expected, "frame {i}");
                if i == 0 {
                    assert_eq!(allocations, [5, 4]);
                }
                if i == 1 {
                    assert_eq!(allocations, [0, 0]);
                }
            }
            if i == 0 {
                insight.save_test("single-bloom")?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU screen lighting, HDR tone mapping and FXAA"]
fn rdg_display_plan_reuses_full_size_lighting_for_fxaa() -> Result<()> {
    use crate::scene3d::bloom::TEST_DISJOINT;
    let _reset = ResetLightingLease;
    let (width, height) = (641, 361);
    let (mut pair, mut root) = single_pyramid_fixture(width, height)?;
    let mut saw_hit = false;
    let mut histories = [
        crate::rdg::FrameHistory::new(1),
        crate::rdg::FrameHistory::new(6),
    ];
    for (frame, (bloom, hdr_input, scale, retain)) in [
        (true, true, 1., false),
        (true, true, 1., false),
        (false, true, 1., true),
        (true, false, 1., false),
        (true, true, 0.5, false),
        (true, true, 1., true),
    ]
    .into_iter()
    .enumerate()
    {
        #[cfg(xrg_live)]
        if frame == 4 {
            root = super::screen::lit_scene(width, height, true)?;
            root.children_mut()[0].write_inputs([
                ("lights", super::compiler::scene_lights()),
                ("shadow-map-size", xrack_runtime::PropertyValue::Int(512)),
                ("ao-softness", xrack_runtime::PropertyValue::Float(10.)),
                ("ssgi-occlusion", xrack_runtime::PropertyValue::Float(0.)),
                ("bloom-levels", xrack_runtime::PropertyValue::Int(5)),
                ("bloom-threshold", xrack_runtime::PropertyValue::Float(0.12)),
                ("lens-flare", xrack_runtime::PropertyValue::Bool(false)),
            ]);
        }
        camera(&mut root, frame as f64 * 0.5 - 2., true);
        root.children_mut()[0].write_inputs([
            ("ssr-scale", xrack_runtime::PropertyValue::Float(scale)),
            ("ssgi-scale", xrack_runtime::PropertyValue::Float(scale)),
            ("bloom", xrack_runtime::PropertyValue::Bool(bloom)),
            ("fxaa", xrack_runtime::PropertyValue::Bool(true)),
            ("scene-exposure", xrack_runtime::PropertyValue::Float(1.08)),
            (
                "scene-dithering",
                xrack_runtime::PropertyValue::Bool(hdr_input),
            ),
            (
                "cache-rendering",
                xrack_runtime::PropertyValue::Bool(retain),
            ),
            ("multisampling", xrack_runtime::PropertyValue::Bool(false)),
        ]);
        let mut reference = None;
        for (index, renderer) in pair.iter_mut().enumerate() {
            TEST_DISJOINT.set(index == 0);
            let before = renderer.scene_draw_stats();
            let history = &mut histories[index];
            let rgba = history
                .record(renderer, |r| {
                    r.snapshot(&root, width, height, 1., &Interaction::default())
                })?
                .rgba;
            history.poll(renderer);
            let trace = history.latest().ok_or("missing display frame")?;
            assert!(trace.issues.is_empty(), "{:?}", trace.issues);
            let stats = renderer.scene_draw_stats();
            assert_eq!(stats.fxaa_passes - before.fxaa_passes, 1);
            if index == 0 {
                assert!(trace.events.iter().all(|e| e["type"] != "display_plan"));
                reference = Some(rgba);
                continue;
            }
            assert!(
                reference.as_ref() == Some(&rgba),
                "FXAA pixels changed at {frame}"
            );
            let expected = hdr_input;
            let scheduled = trace
                .events
                .iter()
                .find(|e| e["type"] == "display_plan")
                .ok_or("no early plan")?;
            saw_hit |= scheduled["cached"] == true;
            let fxaa = trace
                .events
                .iter()
                .find(|e| e["type"] == "handoff" && e["name"] == "FXAA");
            assert_eq!(fxaa.is_some(), expected, "frame {frame} {scheduled}");
            let bytes = trace
                .events
                .iter()
                .filter(|e| e["type"] == "handoff")
                .filter_map(|e| e["bytes"].as_u64())
                .sum::<u64>();
            assert_eq!(scheduled["bytes"], bytes);
            if let Some(event) = fxaa {
                assert_eq!(event["bytes"], u64::from(width) * u64::from(height) * 8);
                assert_eq!(event["source"], "opaque radiance");
                assert_eq!(stats.fxaa_input_allocations, before.fxaa_input_allocations);
            }
            let plan = &trace
                .graphs
                .iter()
                .find(|g| g.0 == scheduled["name"])
                .ok_or("missing display graph")?
                .1;
            assert_eq!(plan.passes.last().map(|p| p.name.as_str()), Some("FXAA"));
            if crate::optimization::setting("XRACK_XRG_VIEW").is_ok_and(|mode| mode != "off") {
                let forward = plan
                    .passes
                    .iter()
                    .find(|p| p.name == "Forward")
                    .ok_or("missing forward declaration")?;
                let trace = plan
                    .passes
                    .iter()
                    .find(|p| {
                        matches!(p.name.as_str(), "trace_shared" | "trace" | "trace_indirect")
                    })
                    .ok_or("missing trace")?;
                assert!(trace.dependencies.contains(&forward.index));
                #[cfg(xrg_live)]
                if frame == 4 {
                    let dependencies = forward
                        .dependencies
                        .iter()
                        .map(|&i| plan.passes[i].name.as_str())
                        .collect::<Vec<_>>();
                    assert!(
                        dependencies.contains(&"Shadow") && dependencies.contains(&"Soften"),
                        "{dependencies:?}"
                    );
                    assert!(
                        plan.resources
                            .iter()
                            .flatten()
                            .any(|r| r.name == "AO visibility" && r.last == forward.index)
                    );
                    assert!(
                        plan.resources
                            .iter()
                            .flatten()
                            .any(|r| r.name == "shadow depth array" && r.last == forward.index)
                    );
                    assert!(
                        plan.resources
                            .iter()
                            .flatten()
                            .any(|r| r.name == "packed shadow rows" && r.last == forward.index)
                    );
                    assert_eq!(
                        bytes,
                        u64::from(width) * u64::from(height) * 8
                            + u64::from(width.div_ceil(2)) * u64::from(height.div_ceil(2)) * 8
                    );
                }
            }
            if frame == 4 {
                trace.save_test("display")?;
            }
            assert_eq!(plan.baseline_bytes - plan.allocated_bytes, bytes);
            println!("display frame={frame} bytes={bytes} fxaa={expected} max_delta=0");
        }
    }
    if let Some(dir) = crate::rdg::Insights::test_folder()? {
        histories[1].poll(&mut pair[1]);
        std::fs::write(dir.join("display-history.html"), histories[1].html())?;
        std::fs::write(
            dir.join("display-history.json"),
            histories[1].json().to_string(),
        )?;
    }
    assert!(saw_hit);
    Ok(())
}

#[test]
#[ignore = "requires a physical GPU, automatic graph optimization and timestamp queries"]
fn rdg_benchmark_single_bloom_handoff() -> Result<()> {
    use crate::scene3d::bloom::TEST_DISJOINT;
    let _reset = ResetLightingLease;
    let (w, h) = match std::env::var("XRACK_RDG_FILTER_HEIGHT").as_deref() {
        Ok("1080") => (1920, 1080),
        Ok("720") => (1280, 720),
        Ok("360") | Err(_) => (640, 360),
        _ => return Err("unsupported Bloom benchmark extent".into()),
    };
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .map(|v| v.parse::<usize>())
        .transpose()?
        .unwrap_or(0)
        % 2;
    let (mut pair, mut root) = single_pyramid_fixture(w, h)?;
    let fxaa = std::env::var_os("XRACK_TEST_DISPLAY_FXAA").is_some();
    let scale = if fxaa { 1. } else { 0.5 };
    root.children_mut()[0].write_inputs([
        ("ssr-scale", xrack_runtime::PropertyValue::Float(scale)),
        ("ssgi-scale", xrack_runtime::PropertyValue::Float(scale)),
        ("fxaa", xrack_runtime::PropertyValue::Bool(fxaa)),
        ("scene-dithering", xrack_runtime::PropertyValue::Bool(fxaa)),
        ("multisampling", xrack_runtime::PropertyValue::Bool(false)),
    ]);
    let input = Interaction::default();
    let target = pair[0].device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Single Bloom handoff"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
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
    let saved = u64::from(w) * u64::from(h) * if fxaa { 8 } else { 2 };
    println!(
        "bloom device={} api={:?} size={w}x{h} saved={saved} first={rotation} fxaa={fxaa}",
        pair[0].adapter.get_info().name,
        pair[0].device.adapter_info().backend
    );
    // Readback and graph diagnostics bracket the timed pairs.
    for round in 0..=150 {
        camera(&mut root, (round % 48) as f64 * 0.17 - 4., true);
        let first = (round + rotation) % 2;
        if round == 0 || round == 150 {
            let mut reference = None;
            for (index, r) in pair.iter_mut().enumerate() {
                TEST_DISJOINT.set(index == 0);
                let count = |r: &Renderer| {
                    let stats = r.scene_draw_stats();
                    if fxaa {
                        stats.fxaa_input_allocations
                    } else {
                        stats.bloom_target_allocations
                    }
                };
                let before = count(r);
                let (result, report) = crate::rdg::capture(|| r.snapshot(&root, w, h, 1., &input));
                let rgba = result?.rgba;
                assert!(report.issues.is_empty(), "{:?}", report.issues);
                let allocated = count(r) - before;
                let name = if fxaa { "FXAA" } else { "Bloom" };
                let bytes = report
                    .events
                    .iter()
                    .find(|e| e["type"] == "handoff" && e["name"] == name)
                    .and_then(|e| e["bytes"].as_u64())
                    .unwrap_or(0);
                assert_eq!(bytes, if index == 0 { 0 } else { saved });
                if round == 0 {
                    assert_eq!(allocated, if fxaa { [1, 0] } else { [5, 4] }[index]);
                }
                if let Some(other) = reference.take() {
                    assert!(rgba == other, "unequal Bloom outputs at frame {round}");
                    assert!(rgba.chunks_exact(4).any(|c| c != &rgba[..4]));
                    println!("bloom check={round} max_delta=0 bytes={bytes}");
                } else {
                    reference = Some(rgba);
                }
            }
            if round == 150 {
                break;
            }
        }
        for i in [first, 1 - first] {
            TEST_DISJOINT.set(i == 0);
            let r = &mut pair[i];
            let id = round as u64 + 1;
            captures[i].sample(r, id, 1);
            let begin = Instant::now();
            let (_, frame) = r.draw_offscreen(&root, &target, 1., &input)?;
            let queued = Instant::now();
            r.device.poll(wgpu::PollType::wait_indefinitely())?;
            let done = Instant::now();
            r.poll_viewport_gpu_timing();
            let rows = captures[i].intervals(id);
            let start = rows
                .iter()
                .map(|row| row.2)
                .min()
                .ok_or("missing frame timing")?;
            let end = rows
                .iter()
                .map(|row| row.3)
                .max()
                .ok_or("missing frame end")?;
            let bloom = rows
                .iter()
                .filter(|row| row.1.to_ascii_lowercase().contains("bloom"))
                .collect::<Vec<_>>();
            assert_eq!(
                bloom.len(),
                9,
                "expected a fixed five-level raster pyramid {rows:?}"
            );
            let duration =
                bloom.iter().map(|r| r.3).max().unwrap() - bloom.iter().map(|r| r.2).min().unwrap();
            println!(
                "pyramid,{round},{i},{},{},{},{duration},{}",
                (queued - begin).as_nanos(),
                (done - begin).as_nanos(),
                end - start,
                rows.len()
            );
            drop(frame);
        }
    }
    Ok(())
}
