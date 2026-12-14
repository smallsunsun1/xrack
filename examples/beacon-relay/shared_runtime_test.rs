//! CPU-only comparison of steady-state updates on the exact same XR source.
use shared_runtime_ui::SharedRuntimeProbe;
use std::time::Instant;
use xrack_interpreter::{HostValue, Program};

#[test]
fn compare_native_updates() -> Result<(), Box<dyn std::error::Error>> {
    let source = include_str!("shared-runtime.xr");
    let preview = xrack_compiler::prepare_preview(
        source,
        "examples/beacon-relay/shared-runtime.xr",
        Default::default(),
    )?;
    let live = Program::from_module(&preview.module)?.create("SharedRuntimeProbe")?;
    let mut aot = SharedRuntimeProbe::new();
    assert!(aot.invoke_prepare());
    assert_eq!(live.invoke("prepare", &[])?, Some(HostValue::Bool(true)));
    for (task, name) in ["character", "blend", "health"].into_iter().enumerate() {
        let n = 480_i64;
        let mut samples = [Vec::new(), Vec::new()];
        let mut expected = None;
        for round in 0..8 {
            for idx in 0..2 {
                let side = idx ^ (round % 2);
                let start = Instant::now();
                let value = if side == 0 {
                    aot.invoke_sample(n, task as i64)
                } else {
                    let Some(HostValue::Int(value)) =
                        live.invoke("sample", &[n.into(), (task as i64).into()])?
                    else {
                        return Err("missing checksum".into());
                    };
                    value
                };
                let elapsed = start.elapsed().as_secs_f64() * 1e6 / n as f64;
                assert!(value > 0);
                assert_eq!(
                    *expected.get_or_insert(value),
                    value,
                    "{name}, round {round}"
                );
                if round > 0 {
                    samples[side].push(elapsed);
                }
            }
        }
        for (backend, mut timings) in ["AOT", "interpreter"].into_iter().zip(samples) {
            timings.sort_by(f64::total_cmp);
            println!(
                "{name} {backend} {:.3} us/update checksum={expected:?}",
                timings[3]
            );
        }
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}
