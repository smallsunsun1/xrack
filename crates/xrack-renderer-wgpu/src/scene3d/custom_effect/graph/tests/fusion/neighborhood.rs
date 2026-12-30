//! Real scene-effect inputs, including the unmodified puzzle3d blur.
use super::super::super::spatial::Policy;
use super::*;
use xrg_plans::graph::naga_ir::{NeighborhoodPath, TileLimit, compile_neighborhood};

const BLUR: &str = include_str!("../../../../../../../../examples/puzzle3d/effects/blur.wgsl");
const EDGE: &str = r#"fn scene_effect(uv:vec2f)->vec4f{
    let offset=vec2f(1.0,0.0)/scene_size();
    let a=scene_color(uv);
    let b=scene_color(uv+offset);
    let c=scene_color(uv+offset);
    return 0.5*a+0.25*(b+c);
}"#;
const OFFSET: &str = r#"fn scene_effect(uv:vec2f)->vec4f{
    let d=scene_effect_parameters().xy / scene_input_size();
    return 0.5*scene_color(uv)+0.25*(scene_color(uv-d)+scene_color(uv+d));
}"#;

fn fx(policy: Policy) -> Effects {
    let mut fx = fused();
    fx.graph.policy = policy;
    fx
}
fn imported(source: &str, xy: [f32; 2]) -> Result<PointEffect, String> {
    PointEffect::parse_neighborhood(
        &shader(source, DepthInput::None, 0, 0, ShaderTextureKinds::PLANAR),
        xy,
    )
}
fn filters(radius: f64) -> Vec<Pass> {
    vec![
        pass("start", GAIN, "", "", 1., [1.13, 0., 0.]),
        pass("x", BLUR, "", "", 1., [radius, 0., 0.]),
        pass("y", BLUR, "", "", 1., [0., radius, 0.]),
        pass("finish", TINT, "", "", 1., [0.9, 1.1, 0.7]),
    ]
}
fn forked(expensive: bool) -> Arc<Chain> {
    chain(vec![
        pass(
            "base",
            if expensive { BLUR } else { GAIN },
            "",
            "",
            1.,
            [1., 0., 0.],
        ),
        pass("left", CURVE, "base", "", 1., [0.; 3]),
        pass("right", TINT, "base", "", 1., [0.75, 0.5, 1.2]),
        pass("join", JOIN, "right", "left", 1., [0.; 3]),
    ])
}

#[test]
fn footprint_and_budget_validation() -> TestResult {
    let gain = imported(GAIN, [1., 0.])?;
    let x = imported(BLUR, [1., 0.])?;
    let y = imported(BLUR, [0., 1.])?;
    let edge = imported(EDGE, [0., 0.])?;
    assert_eq!(x.offsets().len(), 5);
    assert_eq!(edge.offsets(), &[[0, 0], [1, 0]]);
    assert!(imported(BLUR, [0.5, 0.]).is_err());
    assert!(imported(BLUR, [5., 0.]).is_err());
    assert!(imported(BLUR, [f32::NAN, 0.]).is_err());
    assert!(imported(&OFFSET.replace("uv-d", "uv.yx-d"), [1., 1.]).is_err());
    let make = |bytes| {
        compile_neighborhood(
            &[&gain, &x, &y],
            TileLimit { lanes: 256, bytes },
            NeighborhoodPath::Compute,
            true,
            true,
        )
    };
    let p = make(16384)?;
    assert_eq!(p.barriers, 2);
    assert!(p.after.contains("xrs.padding"));
    assert_eq!(
        p.shared_bytes,
        16 * ((p.group[0] + 4) * (p.group[1] + 4) + p.group[0] * (p.group[1] + 4))
    );
    let small = make(2048)?;
    assert!(small.shared_bytes <= 2048 && small.group != p.group);
    assert!(make(8).is_err());
    assert!(
        compile_neighborhood(
            &[&gain, &x, &y, &x, &y],
            TileLimit {
                lanes: 128,
                bytes: 16384
            },
            NeighborhoodPath::Raster,
            true,
            false
        )
        .is_err()
    );
    Ok(())
}

fn verify(
    rig: &mut Rig,
    src: &wgpu::TextureView,
    steps: &Chain,
    expected: u64,
    name: &str,
) -> TestResult {
    let (raw, _, ..) = rig.draw(&mut effects(false), steps, src, false)?;
    let pixels = rig.pixels(&raw)?;
    for choice in [Policy::Tile, Policy::Raster, Policy::Auto] {
        let mut state = fx(choice);
        let (answer, cost, ..) = rig.draw(&mut state, steps, src, false)?;
        println!(
            "path={choice:?} case={name} draws={} attachments={} bytes={}",
            cost.passes, cost.allocations, cost.allocated_bytes
        );
        assert_eq!(cost.passes, expected, "{name} {choice:?}");
        compare(
            &format!("{name}-{choice:?}"),
            &pixels,
            &rig.pixels(&answer)?,
        );
        let (_, warm, ..) = rig.draw(&mut state, steps, src, false)?;
        assert_eq!((warm.allocations, warm.pipelines), (0, 0));
    }
    Ok(())
}

#[test]
fn spatial_gpu_parity() -> TestResult {
    let mut rig = Rig::new(false)?;
    for size in [[3, 7], [67, 35], [128, 64]] {
        let src = rig.source(size);
        rig.queue.write_texture(
            src.texture().as_image_copy(),
            &[0, 0, 0, 0, 1, 0, 0, 1, 0, 1, 2, 2],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(12),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 3,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let mut p = filters(1.);
        for (pass, w) in p.iter_mut().zip([0.45, 0.7, 0.95, 0.35]) {
            pass.strength = w;
        }
        verify(&mut rig, &src, &chain(p), 1, "blur-pair")?;
        verify(
            &mut rig,
            &src,
            &chain(vec![
                pass("gain", GAIN, "", "", 1., [0.82, 0., 0.]),
                pass("right", EDGE, "", "", 1., [0.; 3]),
            ]),
            1,
            "asymmetric",
        )?;
    }
    let src = rig.source([123, 63]);
    verify(&mut rig, &src, &chain(filters(2.)), 1, "large-radius")?;
    let mut mixed = filters(1.);
    mixed[1].strength = 0.375;
    mixed[3].strength = 0.7;
    verify(&mut rig, &src, &chain(mixed), 1, "mixed-strength")?;
    let mut point = fx(Policy::Tune);
    let (_, plain, ..) = rig.draw(&mut point, &chain(colors(1.1, false)), &src, false)?;
    assert_eq!((plain.passes, plain.pipelines), (1, 1));
    assert_eq!(point.graph.feedback.selected, Some(0));
    verify(&mut rig, &src, &forked(false), 3, "recompute")?;
    verify(&mut rig, &src, &forked(true), 4, "writeback")?;
    verify(&mut rig, &src, &chain(filters(1.5)), 4, "fractional")?;
    let mut altered = filters(1.);
    altered[1].scale = 0.5;
    verify(&mut rig, &src, &chain(altered), 4, "grid-change")?;
    Ok(())
}

#[test]
fn spatial_cache_tracks_offsets_and_feedback() -> TestResult {
    let mut rig = Rig::new(true)?;
    let src = rig.source([257, 135]);
    let mut state = fx(Policy::Tune);
    let mut seen = [false; 2];
    for n in 0..90 {
        let mut passes = filters(1.);
        passes[0].parameters[0] = 0.7 + 0.01 * (n % 15) as f32;
        let steps = chain(passes);
        let (answer, stats, ..) = rig.draw(&mut state, &steps, &src, n % 2 == 0)?;
        assert!(matches!(stats.passes, 1 | 3 | 4));
        seen[usize::from(stats.passes == 1)] = true;
        if n % 13 == 0 {
            let (raw, _, ..) = rig.draw(&mut effects(false), &steps, &src, false)?;
            compare("tune", &rig.pixels(&raw)?, &rig.pixels(&answer)?);
        }
        if state.graph.feedback.decisions > 0 {
            break;
        }
    }
    assert!(seen.into_iter().all(|v| v));
    assert_eq!(state.graph.feedback.decisions, 1);
    assert_eq!(state.graph.entries.len(), 1);
    let (_, cost, ..) = rig.draw(&mut state, &chain(filters(0.8)), &src, false)?;
    assert_eq!(cost.passes, 4);
    assert_eq!(state.graph.entries.len(), 2);
    let mut budget = fx(Policy::Tune);
    budget.graph.budget = 257 * 135 * 8;
    for _ in 0..5 {
        let (_, cost, ..) = rig.draw(&mut budget, &chain(filters(1.)), &src, false)?;
        assert_eq!(cost.passes, 1);
        assert_eq!(budget.outputs.len(), 1);
    }
    Ok(())
}

#[test]
fn branch_calibration_reuses_both_attachment_classes() -> TestResult {
    let mut rig = Rig::new(true)?;
    let src = rig.source([173, 119]);
    let mut state = fx(Policy::Tune);
    state.graph.feedback.set_cache(None);
    let fork = forked(false);
    let mut allocations = 0;
    for n in 0..60 {
        let (_, stats, ..) = rig.draw(&mut state, &fork, &src, true)?;
        allocations += stats.allocations;
        if n >= 3 {
            assert_eq!(stats.allocations, 0, "frame {n}");
        }
        if state.graph.feedback.decisions > 0 {
            break;
        }
    }
    assert_eq!(state.graph.feedback.decisions, 1);
    assert_eq!(allocations, 5);
    assert_eq!(state.graph.feedback.calibration_slots, 0);
    assert!(state.outputs.len() <= RETAINED_TARGETS);
    Ok(())
}

#[test]
#[ignore = "GPU timestamps for split draws, fragment replay, and cooperative neighborhoods"]
fn benchmark_neighborhood() -> TestResult {
    let mut rig = Rig::new(true)?;
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0)
        % 4;
    let orders = [[0, 1, 3, 2], [1, 2, 0, 3], [2, 3, 1, 0], [3, 0, 2, 1]];
    let mut one = filters(1.);
    one.remove(2);
    for (name, passes) in [
        ("single", chain(one)),
        ("pair", chain(filters(1.))),
        ("fork", forked(false)),
    ] {
        for size in [[960, 540], [1920, 1080], [3840, 2160]] {
            let src = rig.source(size);
            let mut paths = [
                effects(false),
                fused(),
                fx(Policy::Raster),
                fx(Policy::Tile),
            ];
            let mut reference: Option<Vec<u8>> = None;
            for (i, path) in paths.iter_mut().enumerate() {
                let (out, stats, cpu, _) = rig.draw(path, &passes, &src, false)?;
                println!(
                    "cold,{name},{},{i},{},{},{},{cpu}",
                    size[0], stats.passes, stats.allocations, stats.allocated_bytes
                );
                let output = rig.pixels(&out)?;
                if let Some(ref expected) = reference {
                    compare(&format!("{name}-{}-{i}", size[0]), expected, &output);
                } else {
                    reference = Some(output);
                }
            }
            for round in 0..28 {
                for i in orders[(round + rotation) % 4] {
                    let (_, stats, cpu, ns) = rig.draw(&mut paths[i], &passes, &src, true)?;
                    if round >= 4 {
                        println!(
                            "halo,{name},{},{},{i},{},{cpu},{ns},{}",
                            size[0],
                            round - 4,
                            stats.passes,
                            rig.span_ns.ok_or("missing GPU interval")?
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn spatial_profile_persists_and_background_falls_back() -> TestResult {
    let mut rig = Rig::new(true)?;
    let size = [195, 97];
    let src = rig.source(size);
    let steps = chain(filters(1.));
    let (raw, _, ..) = rig.draw(&mut effects(false), &steps, &src, false)?;
    let expected = rig.pixels(&raw)?;
    let dir = tempfile::tempdir()?;
    let mut saved = None;
    for restore in [false, true] {
        let mut renderer = fx(Policy::Tune);
        renderer.graph.background = !restore;
        let feedback = &mut renderer.graph.feedback;
        feedback.set_cache(crate::scene3d::xrs_profile::Cache::open(
            dir.path().into(),
            &rig.device,
            "effects",
            true,
            "halo-v3",
        ));
        crate::scene3d::xrs_profile::drain();
        let start = Instant::now();
        for frame in 0.. {
            let (img, stats, ..) = rig.draw(&mut renderer, &steps, &src, false)?;
            let profile = &renderer.graph.feedback;
            if restore {
                assert_eq!(profile.restored, 1);
                assert_eq!(profile.selected, saved);
                compare("restored", &expected, &rig.pixels(&img)?);
                break;
            }
            if frame == 0 || profile.decisions > 0 {
                compare("background", &expected, &rig.pixels(&img)?);
            }
            if profile.decisions > 0 {
                saved = profile.selected;
                println!(
                    "profile_ready={frame} draws={} choice={saved:?}",
                    stats.passes
                );
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(25));
        }
        crate::scene3d::xrs_profile::drain();
    }
    Ok(())
}

#[test]
#[ignore = "include exploration and time spent after calibration in the same stream"]
fn benchmark_auto_depth() -> TestResult {
    let mut rig = Rig::new(true)?;
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        % 6;
    let orders = [
        [0, 1, 2],
        [2, 1, 0],
        [1, 2, 0],
        [0, 2, 1],
        [2, 0, 1],
        [1, 0, 2],
    ];
    let frames = std::env::var("XRACK_EFFECT_FRAMES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(72)
        .clamp(72, 1200);
    let mut single = filters(1.);
    single.remove(2);
    for (name, chain) in [
        ("single", chain(single)),
        ("pair", chain(filters(1.))),
        ("fork", forked(false)),
    ] {
        for size in [[960, 540], [1920, 1080], [3840, 2160]] {
            let src = rig.source(size);
            let mut paths = [fused(), fx(Policy::Auto), fx(Policy::Tune)];
            paths[2].graph.feedback.set_cache(None);
            for round in 0..frames {
                for i in orders[(round + rotation) % 6] {
                    let (_, stats, cpu, ns) = rig.draw(&mut paths[i], &chain, &src, true)?;
                    let feedback = &paths[i].graph.feedback;
                    if stats.allocations != 0 {
                        println!(
                            "alloc,{name},{},{round},{i},{},{}",
                            size[0], stats.allocations, stats.allocated_bytes
                        );
                    }
                    println!(
                        "stream,{name},{},{round},{i},{},{},{},{cpu},{ns},{}",
                        size[0],
                        stats.passes,
                        feedback.selected.unwrap_or(0),
                        feedback.decisions,
                        rig.span_ns.ok_or("missing GPU interval")?
                    );
                }
            }
            assert!(paths[2].graph.feedback.decisions > 0);
        }
    }
    Ok(())
}
