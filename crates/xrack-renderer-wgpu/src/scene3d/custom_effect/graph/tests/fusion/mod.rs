use super::*;
use xrack_runtime::scene_effect::Pass;
use xrg_plans::graph::naga_ir::{PointEffect, fuse_effects};

const GAIN: &str = include_str!("../../../../../../../../mlir/examples/effects/gain.wgsl");
const CURVE: &str = include_str!("../../../../../../../../mlir/examples/effects/curve.wgsl");
const TINT: &str = include_str!("../../../../../../../../mlir/examples/effects/tint.wgsl");
const ALPHA: &str = r#"fn scene_effect(uv:vec2f)->vec4f{
    let c=scene_color(uv);
    return vec4f(c.rgb-vec3f(0.04),c.a*scene_effect_parameters().x);
}"#;

fn parsed(source: &str) -> Result<PointEffect, String> {
    PointEffect::parse(&shader(
        source,
        DepthInput::None,
        0,
        0,
        ShaderTextureKinds::PLANAR,
    ))
}
fn fused() -> Effects {
    let mut fx = effects(true);
    fx.graph.fuse = true;
    fx
}
fn colors(gain: f64, partial: bool) -> Vec<Pass> {
    let mut steps = vec![
        pass("gain", GAIN, "", "", 1., [gain, 0., 0.]),
        pass("curve", CURVE, "", "", 1., [0.; 3]),
        pass("tint", TINT, "", "", 1., [0.9, 1.1, 0.8]),
    ];
    if partial {
        for (p, w) in steps.iter_mut().zip([0.75, 0.25, 0.6]) {
            p.strength = w;
        }
    }
    steps
}
#[test]
fn effects_require_same_pixel_and_preserve_half_conversions() -> TestResult {
    let a = parsed(GAIN)?;
    let b = parsed(CURVE)?;
    let c = parsed(TINT)?;
    assert!(parsed(FILTER).is_err());
    for invalid in [
        "fn scene_effect(uv:vec2f)->vec4f{return scene_color(uv.yx);}",
        "fn scene_effect(uv:vec2f)->vec4f{return scene_color(uv + vec2f(0.01));}",
        "fn scene_effect(uv:vec2f)->vec4f{return dpdx(scene_color(uv));}",
        "fn scene_effect(uv:vec2f)->vec4f{if uv.x<0.2{discard;}return scene_color(uv);}",
        "fn scene_effect(uv:vec2f)->vec4f{return textureLoad(xr_effect_color,vec2i(0),0);}",
        "fn scene_effect(uv:vec2f)->vec4f{return scene_original_color(uv);}",
        "fn scene_effect(uv:vec2f)->vec4f{return vec4f(scene_input_size(),0.,1.);}",
    ] {
        assert!(parsed(invalid).is_err(), "{invalid}");
    }
    assert!(fuse_effects(&[&a], true, false).is_err());
    fuse_effects(&[&a; 11], false, false)?;
    assert!(fuse_effects(&[&a; 1022], false, false).is_err());
    for metal in [false, true] {
        let p = fuse_effects(&[&a, &b, &c], metal, true)?;
        assert_eq!(p.before.matches("xrs.materialize").count(), 2);
        assert!(!p.after.contains("xrs.materialize"));
        assert_eq!(p.after.matches("xrs.half_color").count(), 2);
        assert_eq!(p.after.matches("xrs.apply_effect").count(), 3);
        assert_eq!(
            p.module
                .entry_points
                .iter()
                .filter(|e| e.stage == wgpu::naga::ShaderStage::Fragment)
                .count(),
            1
        );
    }
    Ok(())
}

pub(super) fn compare(case: &str, reference: &[u8], actual: &[u8]) {
    assert_eq!(reference.len(), actual.len());
    let mut changed = 0;
    let mut max = 0f32;
    let mut sum = 0f64;
    for (a, b) in reference
        .as_chunks::<4>()
        .0
        .iter()
        .zip(actual.as_chunks::<4>().0)
    {
        let (a, b) = (f32::from_le_bytes(*a), f32::from_le_bytes(*b));
        let diff = (a - b).abs();
        assert!(diff.is_finite());
        max = max.max(diff);
        sum += f64::from(diff);
        changed += usize::from(a != b);
    }
    let n = reference.len() / 4;
    println!("parity,{case},{changed},{n},{max},{}", sum / n as f64);
    assert!(max <= 0.002, "{case}: max_abs={max}");
}

#[test]
fn render_feature_authored_chain_uses_the_application_policy() -> TestResult {
    let mut rig = Rig::new(false)?;
    let source = rig.source([113, 71]);
    let scene = chain(colors(1.25, true));
    let (reference, raw, ..) = rig.draw(&mut effects(false), &scene, &source, false)?;
    assert_eq!(raw.passes, 3);
    let mut app = Effects::default();
    let (actual, stats, ..) = rig.draw(&mut app, &scene, &source, false)?;
    let mode = crate::optimization::setting("XRACK_XRG_EFFECTS");
    println!(
        "authored effects={mode:?} route={} passes={}",
        stats.route, stats.passes
    );
    if mode.as_deref() == Ok("off") {
        assert_eq!(stats.passes, 3);
        assert!(app.graph.entries.is_empty());
    } else if !app.graph.background && matches!(mode.as_deref(), Ok("tune" | "auto" | "fuse")) {
        assert_eq!((stats.route, stats.passes), ("xrs-fused", 1));
    } else if !app.graph.background && mode.as_deref() == Ok("mlir") {
        assert_eq!((stats.route, stats.passes), ("xrg-mlir", 3));
    }
    compare("authored", &rig.pixels(&reference)?, &rig.pixels(&actual)?);
    Ok(())
}

#[test]
fn render_feature_live_long_point_chains() -> TestResult {
    let mut rig = Rig::new(false)?;
    let src = rig.source([71, 39]);
    let mut direct = effects(false);
    let mut combined = fused();
    for (count, draws) in [(11, 1), (33, 2)] {
        let steps = chain(
            (0..count)
                .map(|i| pass(&i.to_string(), GAIN, "", "", 1., [0.98, 0., 0.]))
                .collect(),
        );
        let (reference, old, ..) = rig.draw(&mut direct, &steps, &src, false)?;
        let (output, new, ..) = rig.draw(&mut combined, &steps, &src, false)?;
        assert_eq!((old.passes, new.passes), (count, draws));
        compare(
            "long-point-sequence",
            &rig.pixels(&reference)?,
            &rig.pixels(&output)?,
        );
    }
    Ok(())
}

#[test]
fn render_feature_mixed_strength_cache_preserves_alpha() -> TestResult {
    let mut rig = Rig::new(false)?;
    let src = rig.source([71, 39]);
    let mut direct = effects(false);
    let mut optimized = fused();
    optimized.graph.policy = super::super::spatial::Policy::Auto;
    for strengths in [[1., 1., 1.], [1., 0.3, 1.], [0.2, 1., 0.6], [1., 1., 1.]] {
        let mut stages = Vec::new();
        for (i, w) in strengths.into_iter().enumerate() {
            let mut stage = pass(&i.to_string(), ALPHA, "", "", 1., [0.85, 0., 0.]);
            stage.strength = w;
            stages.push(stage);
        }
        let steps = chain(stages);
        let (original, _, ..) = rig.draw(&mut direct, &steps, &src, false)?;
        let (actual, stats, ..) = rig.draw(&mut optimized, &steps, &src, false)?;
        assert_eq!(stats.passes, 1);
        compare(
            "mixed-strength",
            &rig.pixels(&original)?,
            &rig.pixels(&actual)?,
        );
    }
    Ok(())
}

#[test]
fn fused_effects_gpu_parity_and_cache() -> TestResult {
    let mut rig = Rig::new(false)?;
    let mut direct = effects(false);
    let mut combined = fused();
    for (size, gain, partial) in [
        ([128, 64], 1.25, false),
        ([128, 64], 0.9, false),
        ([128, 64], 1.2, true),
        ([137, 77], 1.4, true),
        ([3, 17], 0.8, false),
    ] {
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
        let steps = chain(colors(gain, partial));
        let (unfused, old, ..) = rig.draw(&mut direct, &steps, &src, false)?;
        let (out, new, ..) = rig.draw(&mut combined, &steps, &src, false)?;
        assert_eq!((old.passes, new.passes), (3, 1));
        assert_eq!(
            combined.graph.entries.len(),
            1,
            "animation must reuse the pipeline"
        );
        assert_eq!(old.pixels, new.pixels * 3);
        compare(
            &format!("three-{}-{gain}-{partial}", size[0]),
            &rig.pixels(&unfused)?,
            &rig.pixels(&out)?,
        );
        let (_, warm, ..) = rig.draw(&mut combined, &steps, &src, false)?;
        assert_eq!((warm.allocations, warm.pipelines), (0, 0));
    }
    // Same graph topology, different bodies. Reusing the prior module here
    // would render stale shader code even though the number of draws agrees.
    let src = rig.source([123, 67]);
    let mut steps = colors(1.1, false);
    steps[1].source = ALPHA.into();
    steps[1].parameters = [0.65, 0., 0.];
    let alternate = chain(steps);
    let (a, _, ..) = rig.draw(&mut direct, &alternate, &src, false)?;
    let (b, stats, ..) = rig.draw(&mut combined, &alternate, &src, false)?;
    assert_eq!(stats.passes, 1);
    assert_eq!(combined.graph.entries.len(), 2);
    compare("alpha", &rig.pixels(&a)?, &rig.pixels(&b)?);
    Ok(())
}

#[test]
fn partial_fusion_keeps_real_image_barriers() -> TestResult {
    let mut rig = Rig::new(false)?;
    let src = rig.source([129, 65]);
    let mut direct = effects(false);
    let mut combined = fused();
    let mut blur = colors(1.25, false);
    blur.push(pass("blur", FILTER, "", "", 1., [1., 2., 0.95]));
    blur.extend(colors(0.8, true));
    let mut scaled = colors(1.1, false);
    scaled[0].scale = 0.5;
    let mut unorm = colors(1.1, false);
    unorm[0].format = OutputFormat::Rgba8;
    let mut shared = colors(1.25, false);
    shared.push(pass("join", JOIN, "", "gain", 1., [0.; 3]));
    let mut named = colors(1.2, false);
    named.insert(0, pass("init", FILTER, "", "", 1., [0., 1., 0.9]));
    named[1] = pass("gain", GAIN, "init", "", 1., [1.2, 0., 0.]);
    let mut repeated = colors(1.25, true);
    repeated.extend(colors(0.82, true));
    for (case, steps, draws) in [
        ("blur", blur, 3),
        ("scale", scaled, 2),
        ("unorm", unorm, 2),
        ("shared", shared, 3),
        ("named", named, 2),
        ("six", repeated, 1),
    ] {
        let steps = chain(steps);
        let (a, _, ..) = rig.draw(&mut direct, &steps, &src, false)?;
        let (b, stats, ..) = rig.draw(&mut combined, &steps, &src, false)?;
        assert_eq!(stats.passes, draws, "{case}");
        compare(case, &rig.pixels(&a)?, &rig.pixels(&b)?);
    }
    Ok(())
}

// While the planning job owns its own MLIR context, input values may keep
// changing. No command is retained by the worker; a new frame always uploads
// its own values, even when the shader was requested by an earlier frame.
#[test]
fn background_pipeline_publishes_only_complete_chains() -> TestResult {
    let mut rig = Rig::new(false)?;
    let src = rig.source([193, 91]);
    let mut fx = fused();
    fx.graph.background = true;
    let mut original = effects(false);
    let start = Instant::now();
    for tick in 0.. {
        assert!(start.elapsed() < Duration::from_secs(15));
        let scene = chain(colors(0.75 + (tick % 13) as f64 * 0.05, true));
        let (output, stats, ..) = rig.draw(&mut fx, &scene, &src, false)?;
        assert!(matches!(stats.passes, 1 | 3));
        if tick == 0 || stats.passes == 1 {
            let (expected, _, ..) = rig.draw(&mut original, &scene, &src, false)?;
            compare("async", &rig.pixels(&expected)?, &rig.pixels(&output)?);
        }
        if stats.passes == 1 {
            assert_eq!(fx.graph.entries.len(), 1);
            println!("background_ready_in_calls={}", tick + 1);
            break;
        }
    }
    Ok(())
}

#[test]
fn fused_chain_retains_external_writes_and_original_aliases() -> TestResult {
    let mut g = Rig::new(false)?;
    let size = [97, 63];
    let src = g.source(size);
    let mut fx = fused();
    let mut original = effects(false);
    let scene = chain(colors(1.1, false));
    let (a, _, ..) = g.draw(&mut original, &scene, &src, false)?;
    let target = Attachment {
        size,
        view: attachment_view(
            &g.device,
            size,
            HDR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            "external output",
        ),
    };
    let (b, stats, ..) = g.draw_to(&mut fx, &scene, &src, false, Some(&target))?;
    assert_eq!(b.view, target.view);
    assert_eq!(stats.passes, 2);
    compare("external", &g.pixels(&a)?, &g.pixels(&b)?);

    let mut rows = colors(1., false);
    rows.insert(1, pass("duplicate", GAIN, "original", "", 1., [1., 0., 0.]));
    rows[2] = pass("curve", CURVE, "duplicate", "", 1., [0.; 3]);
    rows.push(pass("join", JOIN, "", "gain", 1., [0.; 3]));
    let aliases = chain(rows);
    let (a, _, ..) = g.draw(&mut original, &aliases, &src, false)?;
    let (b, stats, ..) = g.draw(&mut fx, &aliases, &src, false)?;
    assert_eq!(stats.passes, 3);
    compare("alias", &g.pixels(&a)?, &g.pixels(&b)?);
    Ok(())
}

#[test]
#[ignore = "paired GPU effect fusion timings"]
fn benchmark_point_fusion() -> TestResult {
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
    let mut six = colors(1.25, true);
    six.extend(colors(0.84, true));
    let mut split = colors(1.25, false);
    split.push(pass("blur", FILTER, "", "", 1., [1., 1., 0.92]));
    split.extend(colors(0.91, true));
    for (case, steps, expected) in [
        ("point", chain(colors(1.25, false)), 1),
        ("blend", chain(six), 1),
        ("barrier", chain(split), 3),
        ("fork", fork(0.9, 0.9, false), 5),
    ] {
        for size in [[960, 540], [1920, 1080], [3840, 2160]] {
            let src = rig.source(size);
            let mut variants = [effects(false), effects(true), fused()];
            let mut images: [Option<Vec<u8>>; 3] = Default::default();
            for i in orders[rotation] {
                let (out, stats, cpu, _) = rig.draw(&mut variants[i], &steps, &src, false)?;
                println!(
                    "cold,{case},{},{i},{},{},{},{cpu}",
                    size[0], stats.passes, stats.allocations, stats.allocated_bytes
                );
                if i == 2 {
                    assert_eq!(stats.passes, expected);
                }
                images[i] = Some(rig.pixels(&out)?);
            }
            let [Some(reference), Some(planned), Some(actual)] = images else {
                panic!("missing readback")
            };
            assert!(planned == reference);
            compare(&format!("{case}-{}", size[0]), &reference, &actual);
            for round in 0..30 {
                for i in orders[(round + rotation) % 6] {
                    let (_, stats, cpu, gpu) = rig.draw(&mut variants[i], &steps, &src, true)?;
                    assert_eq!((stats.allocations, stats.pipelines), (0, 0));
                    if round >= 6 {
                        println!(
                            "fusion,{case},{},{},{i},{},{cpu},{gpu}",
                            size[0],
                            round - 6,
                            stats.passes
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn failed_program_reverts_to_the_original_materialized_route() -> TestResult {
    let mut rig = Rig::new(false)?;
    let src = rig.source([93, 59]);
    let mut rows = colors(1.2, false);
    rows[1].source = "invalid effect".into();
    let broken = chain(rows);
    let mut optimized = fused();
    let (a, orig, ..) = rig.draw(&mut effects(false), &broken, &src, false)?;
    let (b, new, ..) = rig.draw(&mut optimized, &broken, &src, false)?;
    assert_eq!((orig.passes, new.passes), (2, 2));
    assert!(rig.pixels(&a)? == rig.pixels(&b)?);
    Ok(())
}

mod neighborhood;
