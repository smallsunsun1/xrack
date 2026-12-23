#![cfg(test)]

mod spatial_queries_test;

use game_queries_ui::GameQueries;
use xrack_compiler::{mlir, parse};
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

fn modules() -> (mlir::Module, mlir::Module) {
    let source = include_str!("pass_cases/game_queries.xr");
    let raw = mlir::lower_module(&parse(source).unwrap(), "game_queries.xr").unwrap();
    raw.verify().unwrap();
    let optimized = mlir::Module::parse(&raw.to_mlir())
        .unwrap()
        .optimize()
        .unwrap();
    optimized.verify().unwrap();
    (raw, optimized)
}

fn instance(module: &mlir::Module) -> Instance {
    Program::from_module(module)
        .unwrap()
        .create("GameQueries")
        .unwrap()
}

#[test]
fn keyed_game_queries_keep_first_match_and_lazy_fallback_across_edits() {
    let (raw, optimized) = modules();
    assert!(!raw.to_mlir().contains("xr.model_find"));
    let ir = optimized.to_mlir();
    assert_eq!(ir.matches("\"xr.model_find\"").count(), 3);
    assert_eq!(ir.matches("\"xr.model_at\"").count(), 1);
    let reloaded = mlir::Module::parse(&ir).unwrap();
    let mut aot = GameQueries::new();
    let players = [instance(&raw), instance(&reloaded)];
    let check = |aot: &GameQueries, hp, slot| {
        assert_eq!(aot.get_hp(), hp);
        assert_eq!(aot.get_slot(), slot);
        for player in &players {
            assert_eq!(player.get("hp"), Ok(Value::Int(hp)));
            assert_eq!(player.get("slot"), Ok(Value::Int(slot)));
        }
    };
    let invoke = |name, args: &[Value]| {
        for player in &players {
            player.invoke(name, args).unwrap();
        }
    };
    check(&aot, -100, -1);
    aot.invoke_spawn(96);
    invoke("spawn", &[Value::Int(96)]);
    aot.set_divisor(0);
    for player in &players {
        player.set("divisor", Value::Int(0)).unwrap();
        assert_eq!(
            player.invoke("scan", &[Value::Int(32)]),
            Ok(Some(Value::Int(2880)))
        );
        assert_eq!(player.invoke("other-list", &[]), Ok(Some(Value::Int(77))));
    }
    assert_eq!(aot.invoke_scan(32), 2880);
    assert_eq!(aot.invoke_patrol(256, "unit-95".into()), 128 * (90 + 95));
    for player in &players {
        assert_eq!(
            player.invoke(
                "patrol",
                &[Value::Int(256), Value::String("unit-95".into())]
            ),
            Ok(Some(Value::Int(128 * (90 + 95))))
        );
    }
    assert_eq!(aot.invoke_other_list(), 77);
    check(&aot, 90, 96);
    aot.invoke_damage(96);
    invoke("damage", &[Value::Int(96)]);
    check(&aot, 25, 96);
    aot.invoke_despawn(96);
    invoke("despawn", &[Value::Int(96)]);
    check(&aot, 40, 96);
    aot.set_divisor(2);
    for player in &players {
        player.set("divisor", Value::Int(2)).unwrap();
    }
    aot.invoke_despawn(96);
    invoke("despawn", &[Value::Int(96)]);
    check(&aot, -50, -1);
    aot.invoke_reinforce();
    invoke("reinforce", &[]);
    check(&aot, 70, 0);
}

#[test]
fn spatial_norms_preserve_the_hypot_order_and_axis_sources() {
    use xrack_runtime::{Point3D, Vector3D};
    let (raw, optimized) = modules();
    assert_eq!(
        optimized.to_mlir().matches("\"xr.spatial_norm\"").count(),
        2
    );
    let players = [instance(&raw), instance(&optimized)];
    let mut aot = GameQueries::new();
    for (a, b) in [
        (Point3D::new(3., 4., 12.), Point3D::default()),
        (Point3D::new(4., 9., -3.), Point3D::new(1., 5., 9.)),
        (
            Point3D::new(1e300, 2e300, -1e300),
            Point3D::new(-1e300, 0., 1e300),
        ),
        (Point3D::new(1e-300, -3e-300, 1e-301), Point3D::default()),
    ] {
        let v = Vector3D::new(a.x, a.y, a.z);
        let distance = (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z);
        let mixed = a.x.hypot(b.y);
        let speed = a.x.hypot(a.z);
        assert_eq!(aot.invoke_distance(a, b), distance);
        assert_eq!(aot.invoke_speed(v), speed);
        assert_eq!(aot.invoke_mixed(a, b), mixed);
        for player in &players {
            let args = [Value::Point3D(a), Value::Point3D(b)];
            assert_eq!(
                player.invoke("distance", &args),
                Ok(Some(Value::Float(distance)))
            );
            assert_eq!(player.invoke("mixed", &args), Ok(Some(Value::Float(mixed))));
            assert_eq!(
                player.invoke("speed", &[Value::Vector3D(v)]),
                Ok(Some(Value::Float(speed)))
            );
        }
    }
}

#[test]
fn spatial_guards_keep_the_short_circuit_prefix() {
    use xrack_runtime::Vector3D;
    let (raw, optimized) = modules();
    assert_eq!(
        optimized.to_mlir().matches("\"xr.spatial_finite\"").count(),
        1
    );
    let players = [instance(&raw), instance(&optimized)];
    let mut aot = GameQueries::new();
    for (enabled, v, expected) in [
        (false, Vector3D::default(), false),
        (true, Vector3D::new(1., 2., -3.), true),
        (true, Vector3D::new(f64::INFINITY, 2., -3.), false),
        (true, Vector3D::new(1., f64::NAN, -3.), false),
        (true, Vector3D::new(1., 2., f64::NEG_INFINITY), false),
    ] {
        assert_eq!(aot.invoke_finite(enabled, v), expected);
        for player in &players {
            let args = [Value::Bool(enabled), Value::Vector3D(v)];
            assert_eq!(
                player.invoke("finite", &args),
                Ok(Some(Value::Bool(expected)))
            );
        }
    }
}

#[test]
fn never_fuse_calls_or_fresh_projections_even_if_the_spelling_matches() {
    let source = r#"struct CombatRow { id: string }
        export component OnlyOnce inherits Window {
            in property <[CombatRow]> roster;
            pure callback rows() -> [CombatRow] => { root.roster }
            out property <CombatRow> selection <- Model.at(root.rows(),
                Model.index-of(root.rows(), "id", "boss"), CombatRow { id: "absent" });
            out property <CombatRow> filtered <- Model.at(Model.filter(root.roster, "id", "b"),
                Model.index-of(Model.filter(root.roster, "id", "b"), "id", "boss"), CombatRow { id: "" });
        }"#;
    let checked = mlir::lower_module(&parse(source).unwrap(), "independent.xr")
        .unwrap()
        .optimize()
        .unwrap()
        .to_mlir();
    assert!(!checked.contains("xr.model_find"));
    assert!(!checked.contains("xr.indexed"));
    assert_eq!(checked.matches("\"xr.model_at\"").count(), 2);
}

#[test]
fn invalid_query_fields_and_axes_are_rejected_before_loading() {
    let (_, optimized) = modules();
    let text = optimized.to_mlir();
    for (from, to) in [("tag.id", "hp"), ("value = \"xyz\"", "value = \"xyy\"")] {
        let invalid = text.replacen(from, to, 1);
        assert_ne!(invalid, text);
        assert!(
            mlir::Module::parse(&invalid)
                .and_then(|m| m.verify())
                .is_err()
        );
    }
}

#[test]
#[ignore = "manual AOT and interpreter game lookup benchmark"]
fn benchmark_game_queries() {
    use std::{hint::black_box, time::Instant};

    let (raw, optimized) = modules();
    for count in [8, 128, 2048] {
        for alternating in [false, true] {
            let (mut aot, players) = (GameQueries::new(), [instance(&raw), instance(&optimized)]);
            aot.invoke_spawn(count);
            for player in &players {
                player.invoke("spawn", &[Value::Int(count)]).unwrap();
            }
            let second = format!("unit-{}", count - 1);
            let mut run = |mode: usize, queries: i64| {
                let start = Instant::now();
                let expected = if alternating {
                    queries / 2 * (90 + count - 1)
                } else {
                    queries * 90
                };
                if mode == 0 {
                    let total = if alternating {
                        aot.invoke_patrol(queries, second.clone())
                    } else {
                        aot.invoke_scan(queries)
                    };
                    assert_eq!(black_box(total), expected);
                } else {
                    let player = &players[mode - 1];
                    let result = if alternating {
                        player.invoke(
                            "patrol",
                            &[Value::Int(queries), Value::String(second.clone().into())],
                        )
                    } else {
                        player.invoke("scan", &[Value::Int(queries)])
                    };
                    assert_eq!(black_box(result).unwrap(), Some(Value::Int(expected)));
                }
                start.elapsed().as_secs_f64() * 1e9 / queries as f64
            };
            let initial = [run(0, 16), run(1, 16), run(2, 16)];
            let promotion = [run(0, 256), run(1, 256), run(2, 256)];
            let mut samples = [Vec::new(), Vec::new(), Vec::new()];
            for round in 0..9 {
                for step in 0..3 {
                    let mode = (round + step) % 3;
                    samples[mode].push(run(mode, if mode == 0 { 4096 } else { 512 }));
                }
            }
            let median = samples.map(|mut values| {
                values.sort_unstable_by(f64::total_cmp);
                values[4]
            });
            println!(
                "rows={} alternating={alternating} ns/query [AOT, raw interpreter, optimized interpreter] first16={initial:.1?} next256={promotion:.1?} warm={median:.1?}",
                count + 2
            );
        }
    }
}

#[test]
fn decisions_keep_payload_order_lazy_arms_and_game_actions() {
    use game_dispatch_ui::GameDispatch;
    let source = include_str!("pass_cases/game_dispatch.xr");
    let raw = mlir::lower_module(&parse(source).unwrap(), "game_dispatch.xr").unwrap();
    raw.verify().unwrap();
    let optimized = mlir::Module::parse(&raw.to_mlir())
        .unwrap()
        .optimize()
        .unwrap();
    let reloaded = mlir::Module::parse(&optimized.to_mlir()).unwrap();
    reloaded.verify().unwrap();
    let players = [&raw, &reloaded].map(|module| {
        Program::from_module(module)
            .unwrap()
            .create("GameDispatch")
            .unwrap()
    });
    let mut aot = GameDispatch::new();
    aot.invoke_begin();
    assert_eq!(aot.get_hits(), 3);
    assert_eq!(aot.invoke_fixed(), 113);
    assert_eq!(aot.get_calls(), 0);
    assert_eq!(aot.invoke_eager(), 4);
    assert_eq!(aot.get_calls(), 1);
    for player in &players {
        player.invoke("begin", &[]).unwrap();
        assert_eq!(player.get("hits"), Ok(Value::Int(3)));
        assert_eq!(player.invoke("fixed", &[]), Ok(Some(Value::Int(113))));
        assert_eq!(player.get("calls"), Ok(Value::Int(0)));
        assert_eq!(player.invoke("eager", &[]), Ok(Some(Value::Int(4))));
        assert_eq!(player.get("calls"), Ok(Value::Int(1)));
    }
    for (mode, score, nested) in [(0, 0, 5), (1, 0, 5), (2, 9, 14), (3, 14, 21), (0, 0, 5)] {
        aot.invoke_choose(mode);
        assert_eq!(aot.get_score(), score);
        assert_eq!(aot.invoke_nested(2), nested);
        for player in &players {
            player.invoke("choose", &[Value::Int(mode)]).unwrap();
            assert_eq!(player.get("score"), Ok(Value::Int(score)));
            assert_eq!(
                player.invoke("nested", &[Value::Int(2)]),
                Ok(Some(Value::Int(nested)))
            );
        }
    }
    let rust = xrack_compiler::codegen::generate(&optimized)
        .unwrap()
        .to_string();
    assert!(
        rust.contains("Route :: Hold | Route :: Aim | Route :: Chase"),
        "{rust}"
    );
}

#[test]
fn event_equality_checks_payloads_while_kind_only_matches_remain_distinct() {
    use game_dispatch_ui::{GameDispatch, GateEvent};
    use xrack_runtime::RecordValue;

    fn host(event: &GateEvent) -> Value {
        let mut fields = std::collections::BTreeMap::new();
        let tag = match event {
            GateEvent::Signal(name) => {
                fields.insert("_0".into(), Value::String(name.clone().into()));
                0
            }
            GateEvent::Finished => 1,
        };
        fields.insert("discriminant".into(), Value::Int(tag));
        Value::Record(RecordValue::new("GateEvent", fields))
    }
    let source = include_str!("pass_cases/game_dispatch.xr");
    let module = || mlir::lower_module(&parse(source).unwrap(), "game_dispatch.xr").unwrap();
    let players = [module(), module().optimize().unwrap()].map(|m| {
        Program::from_module(&m)
            .unwrap()
            .create("GameDispatch")
            .unwrap()
    });
    let mut aot = GameDispatch::new();
    let events = [
        GateEvent::Signal("open".into()),
        GateEvent::Signal("close".into()),
        GateEvent::Finished,
    ];
    for a in &events {
        for b in &events {
            let same = a == b;
            let kind = std::mem::discriminant(a) == std::mem::discriminant(b);
            assert_eq!(aot.invoke_matches(a.clone(), b.clone()), same);
            assert_eq!(aot.invoke_matches_kind(a.clone(), b.clone()), kind);
            let args = [host(a), host(b)];
            for player in &players {
                assert_eq!(player.invoke("matches", &args), Ok(Some(Value::Bool(same))));
                assert_eq!(
                    player.invoke("matches-kind", &args),
                    Ok(Some(Value::Bool(kind)))
                );
            }
        }
    }
}
