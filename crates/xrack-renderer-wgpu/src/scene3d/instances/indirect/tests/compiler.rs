//! End-to-end comparison with the previous independent GPU selectors.
use super::*;

pub(super) fn scene_lights() -> xrack_runtime::PropertyValue {
    scene_lights_at(5.)
}

pub(super) fn scene_lights_at(yaw: f64) -> xrack_runtime::PropertyValue {
    let rows = (0..20)
        .map(|i| {
            RecordValue::new(
                "Row",
                [
                    (
                        "kind",
                        Value::String(if i == 0 { "directional" } else { "point" }.into()),
                    ),
                    ("x", Value::Float((i % 6) as f64 - 2.5)),
                    ("y", Value::Float((i / 6) as f64 - 1.)),
                    ("z", Value::Float(1.)),
                    ("yaw", Value::Float(yaw)),
                    ("elevation", Value::Float(40.)),
                    ("inner-angle", Value::Float(0.)),
                    ("outer-angle", Value::Float(30.)),
                    ("range", Value::Float(4.)),
                    ("intensity", Value::Float(if i == 0 { 1. } else { 0.3 })),
                    ("color", Value::Color(Color(0xffffffff))),
                    ("casts-shadow", Value::Bool(i == 0)),
                    ("shadow-filter", Value::String("pcf8".into())),
                    ("shadow-radius", Value::Float(1.)),
                    ("shadow-sampling", Value::String("fixed".into())),
                ]
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
            )
        })
        .collect();
    xrack_runtime::PropertyValue::SceneLights(xrack_runtime::scene3d::record_lights(
        &RecordList::new("Row", rows),
    ))
}

#[cfg(xrg_live)]
fn workload(width: u32, height: u32) -> (Node, [xrack_runtime::PropertyValue; 2]) {
    let (mut root, models) = moving_ao_scene(width, height);
    root.children_mut()[0].write_inputs([
        ("lights", scene_lights()),
        ("shadows", xrack_runtime::PropertyValue::Bool(true)),
        ("shadow-map-size", xrack_runtime::PropertyValue::Int(256)),
        ("ao-softness", xrack_runtime::PropertyValue::Float(10.)),
        ("bloom", xrack_runtime::PropertyValue::Bool(true)),
        ("bloom-threshold", xrack_runtime::PropertyValue::Float(0.2)),
        ("bloom-levels", xrack_runtime::PropertyValue::Int(4)),
        ("bloom-strength", xrack_runtime::PropertyValue::Float(0.5)),
    ]);
    (root, models)
}

#[cfg(xrg_live)]
#[test]
#[ignore = "requires live MLIR, timestamp queries and tune mode for view, AO and Bloom"]
fn benchmark_compiled_families() -> Result<()> {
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
    let (mut root, models) = workload(width, height);
    let sparse = std::env::var_os("XRACK_TEST_SPARSE").is_some();
    if sparse {
        root.children_mut()[0].write_input("bloom-level-mask", 9_i64);
    }
    let simple = std::env::var_os("XRACK_TEST_SINGLE_LIGHT").is_some();
    if simple {
        root.children_mut()[0].remove_input("lights");
    }
    let input = Interaction::default();
    for renderer in &mut engines {
        renderer.set_render_quality(crate::RenderQuality::Native);
    }
    let previous = std::env::var_os("XRACK_TEST_PREVIOUS").is_some();
    if previous {
        engines[0].specializations.previous();
    } else {
        engines[0].specializations.independent();
        engines[0]
            .scene3d
            .frame_controller
            .as_mut()
            .ok_or("enable XRACK_XRG_VIEW=tune")?
            .independent();
    }
    assert!(engines[1].set_triangle_calibration(true));
    engines[1].set_triangle_calibration(false);
    let target = engines[0].device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Compiled family benchmark"),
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

    // Keep the original cold-start timing window exactly 256 pairs long.
    // On a cold device the compiler can still be preparing alternatives
    // while frames are presented. Allow one untimed check per such pair,
    // with a hard stop even if the compiler never makes progress.
    const PAIRS: usize = 256;
    let mut pending = std::collections::BTreeSet::from([
        "forward graph",
        "AO workgroup",
        "Bloom prefix",
        "AO + Bloom",
    ]);
    if sparse {
        pending.insert("Bloom graph");
    }
    let mut blocked = 0;
    let mut validation_pairs = 0;
    let mut lengths = std::collections::BTreeSet::new();
    let mut issued = 0;
    for round in 0..2 * PAIRS {
        let measuring = round < PAIRS;
        if !measuring {
            if pending.is_empty() || validation_pairs >= blocked {
                break;
            }
            validation_pairs += 1;
        }
        // The depth cache retains both model poses. A moving view forces the
        // same real AO workload on both arms instead of timing cache hits.
        camera(&mut root, (round % 64) as f64 * 0.12 - 3.8, true);
        root.children_mut()[0].write_input("model", models[1 - round % 2].clone());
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

            let span = |part: &str| -> u64 {
                let selected = rows
                    .iter()
                    .filter(|(_, name, _, _)| name.to_lowercase().contains(part));
                let Some(begin) = selected.clone().map(|r| r.2).min() else {
                    return 0;
                };
                selected.map(|r| r.3).max().unwrap() - begin
            };
            let (gpu, bloom, ao) = (span(""), span("bloom"), span("ambient occlusion"));
            if round == 10 {
                println!("timeline {i} {rows:?}");
            }
            assert!(gpu > 0 && bloom > 0 && ao > 0, "missing intervals {rows:?}");
            if measuring {
                println!(
                    "mix,{round},{i},{},{},{gpu},{bloom},{ao}",
                    (queued - start).as_nanos(),
                    (completed - start).as_nanos()
                );
            }
            drop(image);
            if i == 1 {
                lengths.insert(
                    rows.iter()
                        .filter(|r| r.1.to_lowercase().contains("bloom"))
                        .count(),
                );
                let f = renderer.specialization_feedback();
                let samples = f.iter().map(|e| e.accepted).sum::<u32>();
                // Several old tickets can retire together when a parent
                // comparison temporarily suspends its nested workgroup race.
                let started = renderer.specializations.started();
                assert!(started <= 1, "multiple trials launched in one frame");
                issued += started;
                assert!(samples <= issued, "accepted more results than launched");
                for entry in f.iter().filter(|e| e.settled) {
                    pending.remove(entry.family);
                }
                if measuring && f.iter().any(|e| e.warming && pending.contains(e.family)) {
                    blocked += 1;
                }
                if [31, 127, PAIRS - 1].contains(&round) {
                    println!("choices {round} {f:?}");
                }
            }
        }
    }
    let hits = engines[1].specializations.reuse_hits();
    println!("reuse={hits} bloom_passes={lengths:?}");
    assert!(hits > 0);
    if previous {
        assert_eq!(engines[0].specializations.reuse_hits(), 0);
    }
    println!("measured_pairs={PAIRS} warming_pairs={blocked} validation_pairs={validation_pairs}");
    assert!(
        pending.is_empty(),
        "no completed comparison for {pending:?} after {validation_pairs} validation pairs"
    );
    if !simple
        && !sparse
        && std::env::var_os("XRACK_XRG_PROFILE_CACHE").is_none()
        && let Some((prepared, hits)) = engines[1]
            .scene3d
            .scene
            .as_ref()
            .and_then(|scene| scene.pipelines.receiver_trial_usage())
    {
        let feedback = engines[1].specialization_feedback();
        assert!(
            feedback
                .iter()
                .any(|e| e.family == "forward graph" && e.deferred > 0)
        );
        assert!(
            prepared > 0 && hits > 0,
            "cold receiver was never published or used"
        );
        println!("receiver trial prepared={prepared} hits={hits}");
    }
    if sparse {
        assert!(lengths.contains(&5), "three-level reduction did not run");
    }
    for m in &models {
        camera(&mut root, 4.5, true);
        root.children_mut()[0].write_input("model", m.clone());
        let a = engines[0].snapshot(&root, width, height, 1., &input)?.rgba;
        let b = engines[1].snapshot(&root, width, height, 1., &input)?.rgba;
        assert!(a.chunks_exact(4).any(|p| p != &a[..4]));
        assert_eq!(a.len(), b.len());
        let delta = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        println!(
            "image max_delta={delta} different={}",
            a.iter().zip(&b).filter(|(a, b)| a != b).count()
        );
        assert!(
            delta <= 1,
            "pixel differences exceed one 8-bit rounding step"
        );
    }
    Ok(())
}
