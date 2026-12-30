use super::super::test_support::*;
use super::*;
use std::time::{Duration, Instant};

fn schedule(chain: &Chain) -> Arc<ImagePlan> {
    let region = Region::describe(
        &EffectList::from_chain(chain),
        [512, 256],
        OutputFormats::default(),
    )
    .unwrap_or_else(|| panic!("effect fixture did not produce a schedulable region"));
    compile(&region.passes, false).unwrap_or_else(|error| panic!("effect schedule failed: {error}"))
}

#[test]
fn effect_identity_and_nonlocal_barriers() {
    let template = fork(0.9, 0.9, false);
    let p = schedule(&template);
    assert_eq!((p.tasks, p.slots), (5, 3));
    assert!(p.bindings[2].is_none());
    assert_eq!(p.bindings[0], p.bindings[3]);
    assert_eq!(p.bindings[1], p.bindings[4]);
    assert_eq!(p.bindings[1].unwrap().last_read, 2);
    assert_eq!(schedule(&fork(0.9, 0.8, false)).tasks, 7);
    for variant in 0..4 {
        let mut steps = template.passes().to_vec();
        let x = &mut steps[3];
        match variant {
            0 => x.strength = 0.7,
            1 => x.scale = 0.5,
            2 => x.format = OutputFormat::Rgba8,
            _ => x.source = Arc::from(FILTER.to_owned() + "\n"),
        }
        assert_eq!(schedule(&chain(steps)).tasks, 7);
    }
    for variant in 0..3 {
        let mut steps = template.passes().to_vec();
        let mut p = steps.remove(0);
        match variant {
            0 => p = p.with_history(true),
            1 => p.depth = true,
            _ => {
                p.source = Arc::from(format!(
                    "{}{FILTER}",
                    xrack_runtime::scene_effect::EFFECT_CLOCK_HEADER
                ))
            }
        }
        steps.insert(0, p);
        assert!(
            Region::describe(
                &EffectList::from_chain(&chain(steps)),
                [32, 32],
                OutputFormats::default()
            )
            .is_none()
        );
    }
}

fn effects(compile: bool) -> Effects {
    let mut fx = Effects::default();
    fx.graph.enabled = compile;
    fx.graph.fuse = false;
    fx.graph.policy = Policy::Point;
    fx.graph.background = false;
    fx
}

#[test]
fn changing_graphs_preserve_pixels_and_invalidate_only_structural_keys() -> TestResult {
    let mut rig = Rig::new(false)?;
    let mut reference = effects(false);
    let mut compiled = effects(true);
    for (size, a, c, passes, keys) in [
        ([137, 77], 0.9, 0.9, 5, 1),
        ([137, 77], 0.7, 0.7, 5, 1),
        ([137, 77], 0.9, 0.6, 7, 2),
        ([91, 51], 0.9, 0.9, 5, 2),
        ([1, 17], 0.8, 0.8, 5, 2),
    ] {
        let src = rig.source(size);
        let scene = fork(a, c, false);
        let (unoptimized, before, ..) = rig.draw(&mut reference, &scene, &src, false)?;
        let (optimized, after, ..) = rig.draw(&mut compiled, &scene, &src, false)?;
        assert_eq!(before.passes, 8);
        assert_eq!(after.passes, passes);
        assert_eq!(compiled.graph.entries.len(), keys);
        assert!(rig.pixels(&unoptimized)? == rig.pixels(&optimized)?);
        println!(
            "match size={size:?} gain={a}/{c} draws={}/{} allocations={}/{} bytes={}/{}",
            before.passes,
            after.passes,
            before.allocations,
            after.allocations,
            before.allocated_bytes,
            after.allocated_bytes
        );
        let (_, warm, ..) = rig.draw(&mut compiled, &scene, &src, false)?;
        assert_eq!(warm.allocations, 0);
    }
    let src = rig.source([128, 65]);
    let mut invalid = fork(1., 1., false).passes().to_vec();
    invalid[4].source = "not valid WGSL".into();
    let broken = chain(invalid);
    let (a, before, ..) = rig.draw(&mut reference, &broken, &src, false)?;
    let (b, after, ..) = rig.draw(&mut compiled, &broken, &src, false)?;
    assert_eq!(before.passes, 7);
    assert_eq!(after.passes, 7);
    assert!(rig.pixels(&a)? == rig.pixels(&b)?);
    compiled.graph.entries.clear();
    compiled.graph.background = true;
    let start = Instant::now();
    loop {
        let (_, stats, ..) = rig.draw(&mut compiled, &fork(0.9, 0.9, false), &src, false)?;
        if stats.passes == 5 {
            break;
        }
        assert_eq!(stats.passes, 8);
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    Ok(())
}

#[test]
fn same_frame_branches_and_recycled_targets_match_sequential_pixels() -> TestResult {
    let mut rig = Rig::new(false)?;
    let mut reference = effects(false);
    let mut planned = effects(true);
    for (size, scene, live) in [
        ([137, 77], fork(0.9, 0.9, false), 5),
        ([137, 77], fork(0.8, 0.8, false), 5),
        ([137, 77], fork(0.9, 0.6, false), 7),
        ([77, 51], tree(false), 15),
        ([1, 17], fork(0.7, 0.7, false), 5),
    ] {
        let src = rig.source(size);
        let (expected, _, ..) = rig.draw(&mut reference, &scene, &src, false)?;
        let (actual, stats, ..) = rig.draw(&mut planned, &scene, &src, false)?;
        assert_eq!(stats.route, "xrg-mlir");
        assert_eq!(stats.passes, live);
        assert!(rig.pixels(&expected)? == rig.pixels(&actual)?);
    }
    let mut invalid = fork(1., 1., false).passes().to_vec();
    invalid[4].source = "invalid shader".into();
    let scene = chain(invalid);
    let src = rig.source([119, 75]);
    let (expected, _, ..) = rig.draw(&mut reference, &scene, &src, false)?;
    let (actual, stats, ..) = rig.draw(&mut planned, &scene, &src, false)?;
    assert_ne!(stats.route, "xrg-mlir");
    assert!(rig.pixels(&expected)? == rig.pixels(&actual)?);
    Ok(())
}

#[test]
fn schedule_uses_fewer_textures_with_all_draws_live() -> TestResult {
    let mut g = Rig::new(false)?;
    let src = g.source([169, 99]);
    let full = tree(false);
    let manual = tree(true);
    let plan = schedule(&full);
    assert_eq!(
        plan.order.iter().map(|i| i.index()).collect::<Vec<_>>(),
        [0, 1, 8, 2, 3, 9, 12, 4, 5, 10, 6, 7, 11, 13, 14]
    );
    assert_eq!(plan.slots, 5);
    let mut baseline = effects(false);
    let mut compiled = effects(true);
    let (a, old, ..) = g.draw(&mut baseline, &full, &src, false)?;
    let (b, new, ..) = g.draw(&mut compiled, &full, &src, false)?;
    let (c, hand, ..) = g.draw(&mut effects(false), &manual, &src, false)?;
    assert_eq!([old.passes, new.passes, hand.passes], [15; 3]);
    assert_eq!((old.allocations, new.allocations), (9, 5));
    let original = g.pixels(&a)?;
    assert!(original == g.pixels(&b)?);
    assert!(original == g.pixels(&c)?);
    let (_, cached, ..) = g.draw(&mut compiled, &full, &src, false)?;
    assert_eq!(cached.allocations, 0);
    Ok(())
}

#[test]
#[ignore = "paired effect DAG measurements on a timestamp-capable GPU"]
fn benchmark_effect_graph() -> TestResult {
    let mut g = Rig::new(true)?;
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        % 3;
    let orders = [[0, 1, 2], [1, 2, 0], [2, 0, 1]];
    for (case, full, manual) in [
        ("fork", fork(0.9, 0.9, false), fork(0.9, 0.9, true)),
        ("tree", tree(false), tree(true)),
        ("linear", fork(0.9, 0.9, true), fork(0.9, 0.9, true)),
    ] {
        let region = Region::describe(
            &EffectList::from_chain(&full),
            [960, 540],
            OutputFormats::default(),
        )
        .unwrap();
        {
            let mut samples = Vec::new();
            for _ in 0..51 {
                let start = Instant::now();
                let _ = compile(&region.passes, false)?;
                samples.push(start.elapsed().as_nanos());
            }
            samples.sort_unstable();
            println!("planning,{case},Mlir,{}", samples[25]);
        }
        for size in [[960, 540], [1920, 1080]] {
            let src = g.source(size);
            let mut paths = [effects(false), effects(true), effects(false)];
            let graphs = [&full, &full, &manual];
            let mut expected = None;
            for i in 0..3 {
                let (attachment, stats, cpu, _) = g.draw(&mut paths[i], graphs[i], &src, false)?;
                println!(
                    "cold,{case},{},{i},{},{},{},{cpu}",
                    size[0], stats.passes, stats.allocations, stats.allocated_bytes
                );
                let actual = g.pixels(&attachment)?;
                if let Some(pixels) = &expected {
                    assert!(pixels == &actual, "{case}/{i}");
                } else {
                    expected = Some(actual);
                }
            }
            for round in 0..32 {
                for i in orders[(round + rotation) % 3] {
                    let (_, stats, cpu, gpu) = g.draw(&mut paths[i], graphs[i], &src, true)?;
                    assert_eq!(stats.allocations, 0);
                    if round >= 8 {
                        println!(
                            "effect,{case},{},{},{i},{},{cpu},{gpu}",
                            size[0],
                            round - 8,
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
fn graph_wraps_external_capture_and_protects_prior_input() -> TestResult {
    let mut rig = Rig::new(false)?;
    let size = [131, 73];
    let src = rig.source(size);
    let scene = fork(0.7, 0.7, false);
    let mut fx = effects(true);
    let (first, _, ..) = rig.draw(&mut fx, &scene, &src, false)?;
    let saved = rig.pixels(&first)?;
    let target = Attachment {
        size,
        view: attachment_view(
            &rig.device,
            size,
            HDR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            "capture target",
        ),
    };
    let (external, stats, ..) = rig.draw_to(&mut fx, &scene, &src, false, Some(&target))?;
    assert_eq!(stats.passes, 5);
    assert_eq!(external.view, target.view);
    assert!(
        fx.outputs
            .iter()
            .all(|a| a.view.texture() != target.view.texture())
    );
    assert!(rig.pixels(&external)? == saved);
    let (retained, _, ..) = rig.draw(&mut fx, &scene, &src, false)?;
    let before = rig.pixels(&retained)?;
    let (second, _, ..) = rig.draw(&mut fx, &scene, &retained.view, false)?;
    assert_ne!(retained.view.texture(), second.view.texture());
    assert!(rig.pixels(&retained)? == before);
    let (expected, _, ..) = rig.draw(&mut effects(false), &scene, &retained.view, false)?;
    assert!(rig.pixels(&expected)? == rig.pixels(&second)?);
    Ok(())
}

mod fusion;

#[test]
#[ignore = "paired RDG kernel selection timings, requires XRACK_RDG_BENCH_PACKAGE"]
fn benchmark_rdg_kernels() -> TestResult {
    let package = std::fs::read_to_string(std::env::var("XRACK_RDG_BENCH_PACKAGE")?)?;
    let feature = crate::RenderFeature::from_compiled_effects(
        &package,
        &[[1.13, 0., 0.], [1., 0., 0.], [0., 1., 0.], [0.9, 1.1, 0.7]],
    )?;
    let mut rig = Rig::new(true)?;
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or_default();
    for size in [[1920, 1080], [3840, 2160]] {
        let src = rig.source(size);
        let mut paths = [Effects::default(), Effects::default()];
        paths[0].trials.enabled = false;
        paths[1].trials.enabled = true;
        let mut expected: Option<Vec<u8>> = None;
        for round in 0..64 {
            let order = if (round + rotation) % 2 == 0 {
                [0, 1]
            } else {
                [1, 0]
            };
            for i in order {
                let (out, stats, cpu, gpu) = rig.draw_list(
                    &mut paths[i],
                    EffectList::from_feature(&feature),
                    &src,
                    true,
                    None,
                )?;
                let span = rig.span_ns.ok_or("missing GPU interval")?;
                assert_eq!(stats.passes, 1);
                if round == 0 || round == 63 {
                    let rgba = rig.pixels(&out)?;
                    if let Some(reference) = &expected {
                        fusion::compare("rdg comparison", reference, &rgba);
                    } else {
                        expected = Some(rgba);
                    }
                }
                println!(
                    "rdg,{},{round},{i},{},{cpu},{gpu},{span},{},{}",
                    size[0], stats.route, stats.pipelines, stats.allocated_bytes
                );
            }
        }
    }
    Ok(())
}
