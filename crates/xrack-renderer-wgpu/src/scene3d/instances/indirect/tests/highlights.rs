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
    root.children[0].set_properties([
        ("ambient-occlusion", Value::Bool(false)),
        ("bloom", Value::Bool(true)),
        ("lens-flare", Value::Bool(true)),
        ("bloom-threshold", Value::Float(0.2)),
        ("lens-flare-threshold", Value::Float(0.48)),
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
        root.children[0].set_properties([
            ("ssgi-scale", Value::Float(scale)),
            ("ssr-scale", Value::Float(scale)),
            ("multisampling", Value::Bool(ms)),
            ("cache-rendering", Value::Bool(retain)),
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
            .select_highlights(&e.device, &e.queue, Some(i != 0 || pairs > 0));
    }
    for (glow, flare) in [(3, 5), (4, 1), (4, 4), (5, 3)] {
        root.children[0].set_properties([
            ("bloom-levels", Value::Int(glow)),
            ("lens-flare-blur-levels", Value::Int(flare)),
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
        root.children[0].set_properties([
            ("screen-space-global-illumination", Value::Bool(false)),
            ("screen-space-reflections", Value::Bool(false)),
            ("multisampling", Value::Bool(false)),
            ("ao-softness", Value::Float(10.)),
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
        root.children[0].set_property("ao-softness", Value::Float(softness));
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

#[cfg(all(xrg_live, not(target_family = "wasm")))]
#[test]
#[ignore = "requires native window handoff"]
fn rdg_forward_view_and_deferred_display_share_the_window_graph() -> Result<()> {
    check_linked_views(false, false, true)
}
#[cfg(all(xrg_live, not(target_family = "wasm")))]
#[test]
#[ignore = "requires two native viewports"]
fn rdg_forward_two_viewports_keep_both_display_versions() -> Result<()> {
    check_linked_views(true, false, true)
}
#[cfg(all(xrg_live, not(target_family = "wasm")))]
#[test]
#[ignore = "requires a GPU window"]
fn rdg_forward_direct_color_and_tone_map_without_screen_lighting() -> Result<()> {
    check_linked_views(false, true, false)?;
    check_linked_views(false, true, true)
}
#[cfg(all(xrg_live, not(target_family = "wasm")))]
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
    root.children[0].set_properties([
        ("lights", super::compiler::scene_lights()),
        ("shadow-map-size", Value::Int(512)),
        ("scene-hdr", Value::Bool(true)),
        ("ssgi-occlusion", Value::Float(0.)),
        ("ao-softness", Value::Float(10.)),
        ("scene-brightness", Value::Float(0.86)),
        ("scene-exposure", Value::Float(1.15)),
        ("bloom", Value::Bool(true)),
        ("lens-flare", Value::Bool(false)),
        ("fxaa", Value::Bool(false)),
        ("multisampling", Value::Bool(false)),
    ]);
    if plain {
        root.children[0].set_properties([
            ("screen-space-reflections", Value::Bool(false)),
            ("screen-space-global-illumination", Value::Bool(false)),
            ("scene-hdr", Value::Bool(hdr)),
            ("scene-brightness", Value::Float(if hdr { 0.9 } else { 1. })),
            ("scene-exposure", Value::Float(1.)),
            ("bloom", Value::Bool(false)),
        ]);
    }
    if pair {
        root.children[0].set_property("width", Length(w as f64 * 0.5).into());
        let mut second = root.children[0].clone();
        second.set_property("x", Length(w as f64 * 0.5).into());
        second.set_property("camera-yaw", Value::Float(-8.));
        second.set_property("scene-exposure", Value::Float(0.85));
        root.children.push(second);
    }
    let mut overlay = Node::new("Rectangle", None);
    overlay.set_property("width", Length(48.).into());
    overlay.set_property("height", Length(32.).into());
    overlay.set_property("color", Value::Color(Color(0x4070d0ff)));
    root.children.push(overlay);
    camera(&mut root, 2., true);

    Ok((root, target))
}

/// Compare the same two animated viewports with and without scene packet
/// recording. Each arm owns its history. Alternate order every pair and
/// drain the device after each submission so work cannot leak into a peer.
#[cfg(all(xrg_live, not(target_family = "wasm")))]
#[test]
#[ignore = "manual paired window benchmark"]
fn rdg_benchmark_scene_recording() -> Result<()> {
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
    let pairs = std::env::var("XRACK_RDG_SCENE_PAIRS")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(48)
        .clamp(8, 1024);
    let input = Interaction::default();
    let stack = StackTransitions::default();
    let warmup = 12;
    for timed in [false, true] {
        let mut rows = Vec::with_capacity(pairs);
        let mut misses = 0;
        let mut verified = 0;
        for i in 0..warmup + pairs {
            let id = (i + 1) as u64;
            camera(&mut root, (i % 12) as f64 * 0.4 + 1.0, true);
            root.children[1].set_property("camera-yaw", Value::Float(-8. - (i % 12) as f64 * 0.35));
            let layout =
                Rc::new(arms[0].layout_with_input(&root, Size::new(w as f32, h as f32), &input));
            let mut pair = [[0u64; 5]; 2];
            let mut pixels = None;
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
                if arm == 0 {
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
                    if stages.len() != 2 || stages.iter().any(|p| p.recorded != (arm == 0)) {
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
                if i == warmup - 1 || i == warmup || i == warmup + pairs - 1 {
                    let rgba = crate::PixelReadback::begin(&r.device, &r.queue, &target)
                        .wait(&r.device)?;
                    if let Some(previous) = &pixels {
                        assert!(previous == &rgba, "scene recording changed frame {i}");
                        verified += 1;
                    } else {
                        pixels = Some(rgba);
                    }
                }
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
                "arms":["inline","scene"],"ns":summaries,"raw_ns":rows
            })
        );
    }
    Ok(())
}

#[cfg(all(xrg_live, not(target_family = "wasm")))]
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
    root.children[0].set_properties([
        ("ambient-occlusion", Value::Bool(false)),
        ("bloom", Value::Bool(true)),
        ("lens-flare", Value::Bool(false)),
        ("bloom-threshold", Value::Float(0.12)),
        ("bloom-levels", Value::Int(5)),
        ("bloom-high-quality", Value::Bool(true)),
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
            root.children[0].set_property("scene-exposure", Value::Float(1.05));
        }
        root.children[0].set_properties([
            ("ssr-scale", Value::Float(scale)),
            ("ssgi-scale", Value::Float(scale)),
            ("screen-space-reflections", Value::Bool(enabled)),
            ("screen-space-global-illumination", Value::Bool(enabled)),
            ("multisampling", Value::Bool(ms)),
            ("cache-rendering", Value::Bool(retain || i == 1)),
            ("bloom-level-mask", Value::Int(mask)),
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
            root.children[0].set_properties([
                ("lights", super::compiler::scene_lights()),
                ("shadow-map-size", Value::Int(512)),
                ("ao-softness", Value::Float(10.)),
                ("ssgi-occlusion", Value::Float(0.)),
                ("bloom-levels", Value::Int(5)),
                ("bloom-threshold", Value::Float(0.12)),
                ("lens-flare", Value::Bool(false)),
            ]);
        }
        camera(&mut root, frame as f64 * 0.5 - 2., true);
        root.children[0].set_properties([
            ("ssr-scale", Value::Float(scale)),
            ("ssgi-scale", Value::Float(scale)),
            ("bloom", Value::Bool(bloom)),
            ("fxaa", Value::Bool(true)),
            ("scene-exposure", Value::Float(1.08)),
            ("scene-dithering", Value::Bool(hdr_input)),
            ("cache-rendering", Value::Bool(retain)),
            ("multisampling", Value::Bool(false)),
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
    root.children[0].set_properties([
        ("ssr-scale", Value::Float(scale)),
        ("ssgi-scale", Value::Float(scale)),
        ("fxaa", Value::Bool(fxaa)),
        ("scene-dithering", Value::Bool(fxaa)),
        ("multisampling", Value::Bool(false)),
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
