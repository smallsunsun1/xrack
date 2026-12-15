//! Headless steady-state update benchmark. Compilation, initialization,
//! layout, rendering and presentation are outside the measured region.
use planner_benchmark_ui::PlannersProbe;
#[cfg(not(test))]
use std::time::Instant;
use xrack_interpreter::{HostValue, Program};
const WORKLOADS: [(&str, i64); 11] = [
    ("crowd", 3),
    ("behavior", 1200),
    ("circuit", 96),
    ("visibility", 40),
    ("building", 8),
    ("stage", 40),
    ("clips", 80),
    ("spawn", 240),
    ("world", 96),
    ("drawing", 64),
    ("sector", 640),
];
fn setup() -> Result<(PlannersProbe, xrack_interpreter::Instance), Box<dyn std::error::Error>> {
    let module = xrack_compiler::prepare_preview(
        include_str!("planner-benchmark.xr"),
        "examples/beacon-relay/planner-benchmark.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&module.module)?.create("PlannersProbe")?;
    let mut native = PlannersProbe::new();
    if !native.invoke_prepare() || live.invoke("prepare", &[])? != Some(HostValue::Bool(true)) {
        return Err("planner setup failed".into());
    }
    Ok((native, live))
}

// The same .xr and operations as the benchmark. No clocks, runner-specific
// thresholds or AOT fallback. Check the steady state against a fixed oracle
// so a shared bug that changes both implementations is also visible.
#[test]
fn planners_agree_after_warmup() -> Result<(), Box<dyn std::error::Error>> {
    let (mut native, live) = setup()?;
    let expected: [i64; WORKLOADS.len()] =
        [288, 1200, 6144, 163920, 8, 1280, 5080, 240, 96, 2048, 88128];
    for (task, (name, n)) in WORKLOADS.into_iter().enumerate() {
        for round in 0..3 {
            let actual = native.invoke_sample(n, task as i64);
            let interpreted = live.invoke("sample", &[n.into(), (task as i64).into()])?;
            assert_eq!(
                interpreted,
                Some(HostValue::Int(actual)),
                "{name}, round {round}"
            );
            if let Some(error) = live.take_error() {
                return Err(format!("{name}: {error:?}").into());
            }
            if round != 0 {
                assert_eq!(actual, expected[task], "{name}, round {round}");
            }
        }
    }
    Ok(())
}

#[cfg(not(test))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (mut native, live) = setup()?;
    println!("operation,iterations,checksum,aot_us,interpreter_us");
    for (task, (name, n)) in WORKLOADS.into_iter().enumerate() {
        let mut samples = [Vec::new(), Vec::new()];
        let mut checksum = 0;
        for round in 0..10 {
            let mut results = [0; 2];
            for offset in 0..2 {
                let side = (round + offset) % 2;
                let start = Instant::now();
                results[side] = if side == 0 {
                    native.invoke_sample(n, task as i64)
                } else {
                    let Some(HostValue::Int(v)) =
                        live.invoke("sample", &[n.into(), (task as i64).into()])?
                    else {
                        return Err("missing interpreter result".into());
                    };
                    v
                };
                let us = start.elapsed().as_secs_f64() * 1e6 / n as f64;
                if round != 0 {
                    samples[side].push(us);
                }
            }
            if let Some(error) = live.take_error() {
                return Err(format!("{name}: {error:?}").into());
            }
            if results[0] <= 0 || results[0] != results[1] || round > 1 && checksum != results[0] {
                return Err(
                    format!("{name} checksums differ in round {round}: {results:?}").into(),
                );
            }
            checksum = results[0];
        }
        for side in &mut samples {
            side.sort_by(f64::total_cmp);
        }
        println!(
            "{name},{n},{checksum},{:.3},{:.3}",
            samples[0][4], samples[1][4]
        );
    }
    Ok(())
}
