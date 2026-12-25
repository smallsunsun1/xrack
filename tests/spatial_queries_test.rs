use spatial_queries_ui::SpatialQueries;
use xrack_compiler::{mlir, parse};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

fn modules() -> [mlir::Module; 2] {
    let source = include_str!("pass_cases/spatial_queries.xr");
    let build = || mlir::lower_module(&parse(source).unwrap(), "spatial_queries.xr").unwrap();
    let raw = build();
    raw.verify().unwrap();
    let optimized = build().optimize().unwrap();
    let reloaded = mlir::Module::parse(&optimized.to_mlir()).unwrap();
    reloaded.verify().unwrap();
    [raw, reloaded]
}

fn instance(module: &mlir::Module) -> Instance {
    Program::from_module(module)
        .unwrap()
        .create("SpatialQueries")
        .unwrap()
}

#[test]
fn counts_and_nearest_hits_preserve_filters_order_and_fallbacks() {
    let modules = modules();
    assert_eq!(
        modules[1]
            .to_mlir()
            .matches("\"xr.physics_hit_or\"")
            .count(),
        2
    );
    for n in [0, 1, 2, 3, 64] {
        let mut aot = SpatialQueries::new();
        let players = modules.each_ref().map(instance);
        let check = |name: &str, args: &[Value], expected: Value| {
            for player in &players {
                assert_eq!(
                    player.invoke(name, args).unwrap().as_ref(),
                    Some(&expected),
                    "{name}, n={n}"
                );
            }
        };
        let property = |name: &str, expected: Value| {
            for player in &players {
                assert_eq!(player.get(name).as_ref(), Ok(&expected), "{name}, n={n}");
            }
        };
        assert_eq!(aot.get_count(), 0);
        assert!(!aot.get_occupied());
        property("count", Value::Int(0));
        property("occupied", Value::Bool(false));
        aot.invoke_populate(n);
        for player in &players {
            player.invoke("populate", &[Value::Int(n)]).unwrap();
        }
        assert_eq!(aot.get_count(), n);
        assert_eq!(aot.get_occupied(), n > 0);
        property("count", Value::Int(n));
        property("occupied", Value::Bool(n > 0));
        assert_eq!(aot.invoke_exact(), n == 2);
        assert_eq!(aot.invoke_enough(), n >= 2);
        check("exact", &[], Value::Bool(n == 2));
        check("enough", &[], Value::Bool(n >= 2));
        assert_eq!(aot.invoke_ray_count(), n);
        assert_eq!(aot.invoke_sweeps(), n);
        check("ray-count", &[], Value::Int(n));
        check("sweeps", &[], Value::Int(n));
        let first = aot.get_first();
        let sensor = aot.get_sensor();
        assert!(sensor > 0);
        assert_eq!(first > 0, n > 0);
        assert_eq!(aot.invoke_nearest(true), sensor);
        assert_eq!(aot.invoke_nearest(false), first);
        check("nearest", &[Value::Bool(true)], Value::Int(sensor));
        check("nearest", &[Value::Bool(false)], Value::Int(first));
        assert_eq!(aot.invoke_sweep(), first);
        assert_eq!(aot.invoke_second(), first);
        check("sweep", &[], Value::Int(first));
        check("second", &[], Value::Int(first));
        let misses = if n == 0 { 3 } else { 0 };
        assert_eq!(aot.get_fallbacks(), misses);
        assert_eq!(aot.get_samples(), 2);
        property("fallbacks", Value::Int(misses));
        property("samples", Value::Int(2));
        let after = (n - 1).max(0);
        assert_eq!(aot.invoke_snapshot(), n * 10 + after);
        check("snapshot", &[], Value::Int(n * 10 + after));
        assert_eq!(aot.get_count(), after);
        assert_eq!(aot.get_occupied(), after > 0);
        property("count", Value::Int(after));
        property("occupied", Value::Bool(after > 0));
    }
}

#[test]
fn invariant_spatial_guards_preserve_zero_trips_effects_and_mutation() {
    let modules = modules();
    let players = modules.each_ref().map(instance);
    let mut aot = SpatialQueries::new();
    aot.invoke_populate(4);
    for player in &players {
        player.invoke("populate", &[Value::Int(4)]).unwrap();
    }
    for rounds in [-1, 0, 20] {
        let expected = rounds.max(0);
        assert_eq!(aot.invoke_scan(rounds), expected);
        assert_eq!(aot.invoke_scan_moving(rounds), expected);
        assert_eq!(aot.invoke_scan_callback(rounds), expected);
        for player in &players {
            for method in ["scan", "scan-moving", "scan-callback"] {
                assert_eq!(
                    player.invoke(method, &[Value::Int(rounds)]),
                    Ok(Some(Value::Int(expected)))
                );
            }
        }
    }
    assert_eq!(aot.get_samples(), 20);
    assert_eq!(aot.invoke_scan_write(5), 1);
    assert_eq!(aot.invoke_scan(5), 0);
    for player in &players {
        assert_eq!(player.get("samples"), Ok(Value::Int(20)));
        assert_eq!(
            player.invoke("scan-write", &[Value::Int(5)]),
            Ok(Some(Value::Int(1)))
        );
        assert_eq!(
            player.invoke("scan", &[Value::Int(5)]),
            Ok(Some(Value::Int(0)))
        );
    }
}

#[test]
fn spatial_loops_consume_a_snapshot_even_when_the_body_clears_the_world() {
    let modules = modules();
    let ir = modules[1].to_mlir();
    assert_eq!(ir.matches("xr.spatial_snapshot").count(), 3);
    let mut aot = SpatialQueries::new();
    let players = modules.each_ref().map(instance);
    aot.invoke_populate(5);
    let first = aot.get_first();
    let expected = (0..5).map(|i| (i + 1) * (first + i)).sum::<i64>();
    assert_eq!(aot.invoke_collect(), expected);
    assert_eq!(aot.invoke_visit(), first * 2 + 3);
    assert_eq!(aot.get_samples(), 1);
    assert_eq!(aot.invoke_drain(), expected);
    assert_eq!(aot.invoke_collect(), 0);
    for player in &players {
        player.invoke("populate", &[Value::Int(5)]).unwrap();
        assert_eq!(
            player.invoke("collect", &[]),
            Ok(Some(Value::Int(expected)))
        );
        assert_eq!(
            player.invoke("visit", &[]),
            Ok(Some(Value::Int(first * 2 + 3)))
        );
        assert_eq!(player.get("samples"), Ok(Value::Int(1)));
        assert_eq!(player.invoke("drain", &[]), Ok(Some(Value::Int(expected))));
        assert_eq!(player.invoke("collect", &[]), Ok(Some(Value::Int(0))));
    }
}

#[test]
fn spatial_count_requires_a_positive_limit_and_a_supported_source() {
    let [raw, optimized] = modules();
    let code = optimized.to_mlir();
    let invalid = code.replacen(
        "xr.spatial_snapshot = \"true\"",
        "xr.spatial_snapshot = \"other\"",
        1,
    );
    assert_ne!(invalid, code);
    assert!(
        mlir::Module::parse(&invalid)
            .and_then(|m| m.verify())
            .is_err()
    );
    for bad in ["0 : i64", "-1 : i64", "1 : i32", "\"1\""] {
        let invalid = code.replacen(
            "xr.count_limit = 1 : i64",
            &format!("xr.count_limit = {bad}"),
            1,
        );
        assert_ne!(invalid, code);
        assert!(
            mlir::Module::parse(&invalid)
                .and_then(|m| m.verify())
                .is_err()
        );
    }
    // A list-valued result or a different physics function cannot opt in.
    for op in ["shape-overlap", "add-box"] {
        let original = raw.to_mlir();
        let marker = format!("<{{value = \"{op}\"}}>");
        let invalid = original.replacen(
            &marker,
            &format!("{marker} {{xr.count_limit = 1 : i64}}"),
            1,
        );
        assert_ne!(original, invalid);
        assert!(
            mlir::Module::parse(&invalid)
                .and_then(|m| m.verify())
                .is_err()
        );
    }
}

#[test]
#[ignore = "manual CPU microbenchmark for existence queries"]
fn benchmark_spatial_presence() {
    use std::{hint::black_box, time::Instant};
    let programs = modules()
        .each_ref()
        .map(|module| Program::from_module(module).unwrap());
    for count in [0, 1, 64, 512] {
        let players = programs
            .each_ref()
            .map(|p| p.create("SpatialQueries").unwrap());
        let mut aot = SpatialQueries::new();
        aot.invoke_populate(count);
        for player in &players {
            player.invoke("populate", &[Value::Int(count)]).unwrap();
        }
        let repeats = 512;
        let expected = if count > 0 { repeats } else { 0 };
        let mut samples = [vec![], vec![], vec![]];
        for round in 0..12 {
            for lane in 0..3 {
                let mode = (lane + round) % 3;
                let start = Instant::now();
                if mode == 0 {
                    assert_eq!(black_box(aot.invoke_scan_moving(repeats)), expected);
                } else {
                    assert_eq!(
                        black_box(
                            players[mode - 1]
                                .invoke("scan-moving", &[Value::Int(repeats)])
                                .unwrap()
                        ),
                        Some(Value::Int(expected))
                    );
                }
                if round >= 3 {
                    samples[mode].push(start.elapsed().as_secs_f64() * 1e9 / repeats as f64);
                }
            }
        }
        let median = samples.map(|mut values| {
            values.sort_unstable_by(f64::total_cmp);
            values[4]
        });
        println!(
            "bodies={count} ns per presence check [AOT, raw interpreter, optimized interpreter] {median:.1?}"
        );
    }
}

#[test]
fn comparison_limits_respect_both_operand_orders_and_integer_boundaries() {
    let query = "Model.count(Physics3D.ray-cast-all(root.world, Point3D.new(0, 0, 0), Vector3D.new(1, 0, 0), 100))";
    for (condition, limit) in [
        ("HITS > 2", 3),
        ("2 < HITS", 3),
        ("HITS >= 2", 2),
        ("2 <= HITS", 2),
        ("HITS < 2", 2),
        ("2 > HITS", 2),
        ("HITS <= 2", 3),
        ("2 >= HITS", 3),
        ("HITS == 2", 3),
        ("2 != HITS", 3),
        ("HITS == 0", 1),
        ("HITS >= 0", 1),
        ("HITS < -1", i64::MAX),
        ("HITS == 9223372036854775807", i64::MAX),
        ("HITS == root.threshold", i64::MAX),
    ] {
        let source = format!(
            r#"export component Probe inherits Window {{
            private property <physicsworld3d> world: Physics3D.new(Vector3D.new(0, 0, 0), 0.016);
            in property <int> threshold: 1;
            out property <bool> matched <- {};
            callback add();
            add => {{ Physics3D.add-sphere(root.world, Point3D.new(3, 0, 0), 0.5, 0, 0, 0); }}
        }}"#,
            condition.replace("HITS", query)
        );
        let raw = mlir::lower_module(&parse(&source).unwrap(), "bounds.xr").unwrap();
        let optimized = mlir::Module::parse(&raw.to_mlir())
            .unwrap()
            .optimize()
            .unwrap();
        let code = optimized.to_mlir();
        assert!(
            code.contains(&format!("xr.count_limit = {limit} : i64")),
            "{condition}: {code}"
        );
        let [before, after] = [&raw, &optimized].map(|module| {
            Program::from_module(module)
                .unwrap()
                .create("Probe")
                .unwrap()
        });
        for bodies in 0..5 {
            assert_eq!(
                before.get("matched").unwrap(),
                after.get("matched").unwrap(),
                "{condition}, {bodies}"
            );
            before.invoke("add", &[]).unwrap();
            after.invoke("add", &[]).unwrap();
        }
    }
}

fn batch_modules() -> [mlir::Module; 2] {
    let source = include_str!("pass_cases/batch_queries.xr");
    let build = || mlir::lower_module(&parse(source).unwrap(), "batch_queries.xr").unwrap();
    let raw = build();
    raw.verify().unwrap();
    let opt = build().optimize().unwrap();
    let loaded = mlir::Module::parse(&opt.to_mlir()).unwrap();
    loaded.verify().unwrap();
    [raw, loaded]
}

#[test]
fn agent_batches_preserve_empty_models_duplicates_callbacks_and_accumulators() {
    let modules = batch_modules();
    let ir = modules[1].to_mlir();
    assert_eq!(ir.matches("\"xr.spatial_batch\"").count(), 3);
    assert_eq!(ir.matches("xr.loop_invariant").count(), 3);
    assert!(ir.contains("xr.loop_invariant = \"xr.get_field\""));
    let programs = modules.each_ref().map(|m| Program::from_module(m).unwrap());
    for n in [0_i64, 1, 2, 13, 512] {
        let mut aot = batch_queries_ui::BatchQueries::new();
        aot.invoke_setup(n);
        let damage = n * 7 + n * (n - 1) / 2;
        assert_eq!(aot.invoke_wave_damage(n), damage);
        assert_eq!(aot.invoke_grow_damage(n), damage);
        let hits = (n + 1) / 2;
        assert_eq!(aot.invoke_overlap(), 5 + hits);
        assert_eq!(aot.invoke_visible_agents(), hits);
        assert_eq!(aot.invoke_clear_rays(), n / 2);
        assert_eq!(aot.invoke_per_agent(), hits);
        assert_eq!(aot.get_calls(), n);
        let values = programs
            .each_ref()
            .map(|p| p.create("BatchQueries").unwrap());
        for v in &values {
            v.invoke("setup", &[Value::Int(n)]).unwrap();
            for name in ["wave-damage", "grow-damage"] {
                assert_eq!(
                    v.invoke(name, &[Value::Int(n)]),
                    Ok(Some(Value::Int(damage)))
                );
            }
            for (name, expected) in [
                ("overlap", 5 + hits),
                ("visible-agents", hits),
                ("clear-rays", n / 2),
                ("per-agent", hits),
            ] {
                assert_eq!(
                    v.invoke(name, &[]),
                    Ok(Some(Value::Int(expected))),
                    "{name} at {n}"
                );
            }
            assert_eq!(v.get("calls"), Ok(Value::Int(n)));
        }
        for k in [-1_i64, 0, 1, 7] {
            let expected = (0..k).map(|i| (5 + n + i) as f64).sum();
            assert_eq!(aot.invoke_cost(k, 3., 4.), expected);
            for v in &values {
                assert_eq!(
                    v.invoke("cost", &[Value::Int(k), Value::Float(3.), Value::Float(4.)]),
                    Ok(Some(Value::Float(expected)))
                );
            }
        }
        assert_eq!(aot.invoke_volatile_cost(3), 3 * n + 3);
        for v in &values {
            assert_eq!(
                v.invoke("volatile-cost", &[Value::Int(3)]),
                Ok(Some(Value::Int(3 * n + 3)))
            );
        }
    }
}

#[test]
fn optimization_report_is_opt_in_location_linked_and_does_not_change_output() {
    let source = include_str!("pass_cases/batch_queries.xr");
    let raw = || mlir::lower_module(&parse(source).unwrap(), "agents.xr").unwrap();
    let expected = raw().optimize().unwrap();
    let (actual, report) = raw().optimize_with_report().unwrap();
    assert_eq!(actual.to_mlir(), expected.to_mlir());
    assert_eq!(report["version"], 1);
    let passes = report["passes"].as_array().unwrap();
    assert_eq!(passes[0]["before"], report["before"]);
    assert_eq!(passes.last().unwrap()["after"], report["after"]);
    for p in passes {
        let n = |field: &str| p[field].as_i64().unwrap();
        assert_eq!(n("after"), n("before") + n("added") - n("removed"));
        assert!(n("elapsedUs") >= 0);
    }
    let site = passes
        .iter()
        .find(|p| p["pass"] == "xr-batch-spatial-queries")
        .unwrap()["sites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["operation"] == "xr.spatial_batch")
        .unwrap();
    assert_eq!(site["file"], "agents.xr");
    let line = site["line"].as_u64().unwrap() as usize;
    assert!(source.lines().nth(line - 1).unwrap().contains("Physics3D."));
    assert!(
        report["retained"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["reason"] == "call-in-loop")
    );
    assert!(
        report["retained"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["reason"] == "observable-write")
    );
    let invalid = actual
        .to_mlir()
        .replacen("predicate = \"empty\"", "predicate = \"other\"", 1);
    assert_ne!(invalid, actual.to_mlir());
    assert!(
        mlir::Module::parse(&invalid)
            .and_then(|m| m.verify())
            .is_err()
    );
}

#[test]
#[ignore = "manual CPU microbenchmark for agent batching and scalar loop invariants"]
fn benchmark_agent_batches() {
    use std::{hint::black_box, time::Instant};
    let programs = batch_modules()
        .each_ref()
        .map(|m| Program::from_module(m).unwrap());
    for n in [16, 256, 2048] {
        let mut aot = batch_queries_ui::BatchQueries::new();
        aot.invoke_setup(n);
        let players = programs
            .each_ref()
            .map(|p| p.create("BatchQueries").unwrap());
        for app in &players {
            app.invoke("setup", &[Value::Int(n)]).unwrap();
        }
        for name in ["overlap", "clear-rays", "cost"] {
            let mut samples = [vec![], vec![], vec![]];
            for round in 0..12 {
                for lane in 0..3 {
                    let mode = (round + lane) % 3;
                    let t = Instant::now();
                    let repeats = 4096 / n;
                    for _ in 0..repeats {
                        let v = if mode == 0 {
                            match name {
                                "overlap" => Value::Int(aot.invoke_overlap()),
                                "clear-rays" => Value::Int(aot.invoke_clear_rays()),
                                _ => Value::Float(aot.invoke_cost(n, 3., 4.)),
                            }
                        } else {
                            let args = [Value::Int(n), Value::Float(3.), Value::Float(4.)];
                            players[mode - 1]
                                .invoke(name, if name == "cost" { &args } else { &[] })
                                .unwrap()
                                .unwrap()
                        };
                        let expected = match name {
                            "overlap" => Value::Int(5 + n / 2),
                            "clear-rays" => Value::Int(n / 2),
                            _ => Value::Float((n * (5 + n) + n * (n - 1) / 2) as f64),
                        };
                        assert_eq!(black_box(v), expected);
                    }
                    if round >= 3 {
                        samples[mode].push(t.elapsed().as_secs_f64() * 1e9 / (repeats * n) as f64);
                    }
                }
            }
            let med = samples.map(|mut s| {
                s.sort_by(f64::total_cmp);
                s[4]
            });
            println!(
                "{name} agents={n} ns/row [AOT, raw interpreter, optimized interpreter] {med:.1?}"
            );
        }
    }
}
