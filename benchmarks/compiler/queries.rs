use game_queries_ui::GameQueries;
use query_fixtures::{game_instance, game_modules};
use xrack_runtime::Value;

#[test]
#[ignore = "manual AOT and interpreter game lookup benchmark"]
fn benchmark_game_queries() {
    use std::{hint::black_box, time::Instant};

    let (raw, optimized) = game_modules().unwrap();
    for count in [8, 128, 2048] {
        for alternating in [false, true] {
            let (mut aot, players) = (
                GameQueries::new(),
                [
                    game_instance(&raw).unwrap(),
                    game_instance(&optimized).unwrap(),
                ],
            );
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
