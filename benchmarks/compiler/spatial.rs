use query_fixtures::{spatial_batch_modules, spatial_modules};
use spatial_queries_ui::SpatialQueries;
use xrack_interpreter::Program;
use xrack_runtime::Value;

#[test]
#[ignore = "manual CPU microbenchmark for existence queries"]
fn benchmark_spatial_presence() {
    use std::{hint::black_box, time::Instant};
    let programs = spatial_modules()
        .unwrap()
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
#[ignore = "manual CPU microbenchmark for agent batching and scalar loop invariants"]
fn benchmark_agent_batches() {
    use std::{hint::black_box, time::Instant};
    let programs = spatial_batch_modules()
        .unwrap()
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
