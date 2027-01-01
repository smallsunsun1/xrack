//! Measure the realized choice, including calibration, with the same camera
//! and lighting on both paths. The reference already shares screen traces
//! and the first HDR extraction. Only the second renderer can change policy.
use super::*;
use crate::scene3d::{
    bloom::{TEST_DISJOINT, TEST_PAIRS},
    occlusion::TEST_BATCH,
};

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        TEST_BATCH.set(None);
        TEST_PAIRS.set(0);
        TEST_DISJOINT.set(false);
    }
}
fn select(i: usize) {
    TEST_BATCH.set((i == 0).then_some(false));
    TEST_PAIRS.set(0);
    TEST_DISJOINT.set(i == 0);
}
#[test]
#[ignore = "requires a live renderer, automatic selection and GPU timestamps"]
fn measure_joint_view_against_static_schedule() -> Result<()> {
    let _reset = Reset;
    let gpu = pollster::block_on(crate::RenderDevice::request(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut e = [
        Renderer::with_device(gpu.clone())?,
        Renderer::with_device(gpu)?,
    ];
    for r in &mut e {
        r.set_render_quality(crate::RenderQuality::Native);
    }
    e[0].scene3d.screen_lighting.force_shared_trace = Some(true);
    {
        let r = &mut e[0];
        r.scene3d
            .postprocess
            .select_highlights(&r.device, &r.queue, Some(true));
    }
    let (width, height) = if std::env::var_os("XRACK_TEST_HD").is_some() {
        (1920, 1080)
    } else {
        (1280, 720)
    };
    let mut root = super::screen::lit_scene(width, height, true)?;
    root.children_mut()[0].write_inputs([
        ("lights", super::compiler::scene_lights()),
        ("shadow-map-size", xrack_runtime::PropertyValue::Int(512)),
        ("ao-softness", xrack_runtime::PropertyValue::Float(10.)),
        ("ssgi-scale", xrack_runtime::PropertyValue::Float(0.5)),
        ("ssgi-occlusion", xrack_runtime::PropertyValue::Float(0.)),
        ("bloom", xrack_runtime::PropertyValue::Bool(true)),
        ("lens-flare", xrack_runtime::PropertyValue::Bool(true)),
        ("bloom-levels", xrack_runtime::PropertyValue::Int(5)),
        (
            "lens-flare-blur-levels",
            xrack_runtime::PropertyValue::Int(3),
        ),
        ("bloom-threshold", xrack_runtime::PropertyValue::Float(0.2)),
        (
            "lens-flare-threshold",
            xrack_runtime::PropertyValue::Float(0.48),
        ),
        ("multisampling", xrack_runtime::PropertyValue::Bool(false)),
    ]);
    let target = e[0].device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Joint view"),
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
    let input = Interaction::default();
    let captures = [
        crate::GpuPassCapture::default(),
        crate::GpuPassCapture::default(),
    ];
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or_default();
    println!(
        "device={} backend={:?} size={width}x{height}",
        e[0].adapter.get_info().name,
        e[0].device.adapter_info().backend
    );
    let replay = std::env::var_os("XRACK_TEST_REPLAY").is_some();
    let mut restored = None;
    let mut settled = None;
    let mut trials = std::collections::BTreeSet::new();
    let mut shadow = [false; 2];
    let frames = std::env::var("XRACK_TEST_VIEW_FRAMES")
        .ok()
        .map(|v| v.parse::<usize>())
        .transpose()?
        .unwrap_or(384);
    if frames < 384 {
        return Err("joint benchmark needs at least 384 frames".into());
    }
    for round in 0..frames {
        camera(&mut root, (round % 64) as f64 * 0.105 - 3., true);
        let first = (round + rotation) % 2;
        for i in [first, 1 - first] {
            select(i);
            let r = &mut e[i];
            let id = round as u64 + 1;
            captures[i].sample(r, id, 1);
            let start = Instant::now();
            let (_, image) = r.draw_offscreen(&root, &target, 1., &input)?;
            let queued = Instant::now();
            r.device.poll(wgpu::PollType::wait_indefinitely())?;
            let done = Instant::now();
            r.poll_viewport_gpu_timing();
            let rows = captures[i].intervals(id);
            let begin = rows.iter().map(|r| r.2).min().ok_or("no timestamp")?;
            let end = rows.iter().map(|r| r.3).max().ok_or("no end timestamp")?;
            let count = |tag: &str| {
                rows.iter()
                    .filter(|r| r.1.to_ascii_lowercase().contains(tag))
                    .count()
            };
            let bloom = count("bloom");
            let ao = rows
                .iter()
                .filter(|r| {
                    r.1.to_ascii_lowercase().contains("ambient occlusion")
                        && !r.1.to_ascii_lowercase().contains("depth")
                })
                .count();
            shadow[i] |= count("shadow depth") > 0;
            if i == 1
                && let Some(key) = r.specializations.joint_trial()
            {
                trials.insert(key);
            }
            if round == 1 {
                println!("stages {i} {rows:?}");
            }
            assert!(
                if i == 0 {
                    bloom == 13 && ao == 2
                } else {
                    matches!(bloom, 9 | 11 | 13 | 14) && matches!(ao, 1 | 2)
                },
                "frame {round} arm {i}: {rows:?}"
            );
            if i == 1
                && replay
                && restored.is_none()
                && let Some(label) = r.specializations.joint_replay()
            {
                assert!(
                    trials.is_empty(),
                    "new joint trials before replay {trials:?}"
                );
                let feedback = r.specialization_feedback();
                for family in ["AO workgroup", "SSR + GI", "HDR sample sharing"] {
                    assert!(
                        feedback
                            .iter()
                            .any(|f| f.family == family && f.settled && f.restored),
                        "missing {family} on replay"
                    );
                }
                restored = Some(round);
                println!("restored={round} choice={label}");
            }
            if i == 1 && settled.is_none() && !replay {
                let feedback = r.specialization_feedback();
                if let Some(f) = feedback
                    .iter()
                    .find(|f| f.family == "AO + screen lighting + Bloom" && f.settled)
                {
                    settled = Some(round);
                    println!("settled={round} choice={}", f.program);
                }
            }
            println!(
                "view,{round},{i},{},{},{},{bloom},{ao},{}",
                (queued - start).as_nanos(),
                (done - start).as_nanos(),
                end - begin,
                rows.len()
            );
            drop(image);
        }
    }
    println!("view-coverage shadow={shadow:?} joint={trials:?}");
    assert_eq!(shadow, [true, true]);
    for f in e[1].specialization_feedback() {
        println!("decision {f:?}");
    }
    if replay {
        assert!(
            restored.is_some(),
            "missing joint replay for the shadowed view"
        );
    } else {
        assert!(
            settled.is_some() && trials.len() == 8,
            "automatic joint selection did not cover all eight combinations"
        );
    }
    crate::scene3d::xrs_profile::drain();
    let mut history = crate::rdg::FrameHistory::new(6);
    for k in 0..6 {
        camera(&mut root, k as f64 * 1.1 - 3., true);
        root.children_mut()[0].write_input(
            "shadow-map-size",
            xrack_runtime::PropertyValue::Int(if k % 2 == 0 { 256 } else { 512 }),
        );
        let mut before = None;
        for (i, r) in e.iter_mut().enumerate() {
            select(i);
            if i == 0 {
                before = Some(r.snapshot(&root, width, height, 1., &input)?.rgba);
                continue;
            }
            let pixels = history
                .record(r, |r| r.snapshot(&root, width, height, 1., &input))?
                .rgba;
            history.poll(r);
            let report = history.latest().ok_or("no frame capture")?;
            assert!(report.issues.is_empty(), "{:?}", report.issues);
            let (_, plan) = report
                .graphs
                .iter()
                .find(|(s, _)| s == "frame attachments")
                .ok_or("missing frame capture")?;
            if let Some(depth) = plan
                .passes
                .iter()
                .find(|p| p.name == "XRack 3D shadow depth")
            {
                assert!(
                    plan.passes
                        .iter()
                        .any(|p| p.dependencies.contains(&depth.index)),
                    "unconsumed shadow layer"
                );
            }
            let reference = before.take().ok_or("no reference")?;
            assert_eq!(pixels.len(), reference.len());
            let delta = pixels
                .iter()
                .zip(reference)
                .map(|(x, y)| x.abs_diff(y))
                .max()
                .unwrap();
            println!("view-check {k} max_delta={delta}");
            assert_eq!(delta, 0);
            assert!(pixels.chunks_exact(4).any(|p| p != &pixels[..4]));
        }
    }
    let data = history.json();
    let frames = data["frames"].as_array().ok_or("missing captured frames")?;
    assert_eq!(frames.len(), 6);
    assert!(frames.iter().all(|f| {
        f["graphs"].as_array().is_some_and(|graphs| {
            graphs.iter().any(|g| {
                g["scope"] == "frame attachments"
                    && g["plan"]["metrics"]["path"]["work_ns"]
                        .as_u64()
                        .is_some_and(|v| v > 0)
            })
        })
    }));
    if let Some(dir) = crate::rdg::Insights::test_folder()? {
        std::fs::write(dir.join("mixed.html"), history.html())?;
        std::fs::write(
            dir.join("mixed-frames.json"),
            serde_json::to_vec_pretty(&data)?,
        )?;
    }
    Ok(())
}
