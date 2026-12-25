use transform2d_ui::TransformProbe;
use xrack_interpreter::load_mlir;
use xrack_runtime::{Length, Value};

const SOURCE: &str = include_str!("../../tests/rendering/transforms/transform2d.xr");

#[test]
#[ignore = "manual AOT/interpreter transform-binding benchmark"]
fn benchmark_transform_binding() -> Result<(), Box<dyn std::error::Error>> {
    use std::{hint::black_box, time::Instant};

    const UPDATES: usize = 512;
    let mut aot = TransformProbe::new();
    let compiled = xrack_compiler::compile(SOURCE, "transform2d.xr")?;
    let interpreted = load_mlir(&compiled.mlir)?.create("TransformProbe")?;
    fn run(
        name: &str,
        mut update: impl FnMut(f64) -> Result<Length, Box<dyn std::error::Error>>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut samples = Vec::new();
        for round in 0..36 {
            let start = Instant::now();
            for step in 0..UPDATES {
                let dx = black_box((step % 47) as f64 + 0.25);
                black_box(update(dx)?);
            }
            if round >= 6 {
                samples.push(start.elapsed().as_secs_f64() * 1e9 / UPDATES as f64);
            }
        }
        samples.sort_unstable_by(f64::total_cmp);
        println!(
            "{name} transform binding p50={:.1} ns p95={:.1} ns",
            samples[14], samples[28]
        );
        Ok(())
    }
    let compiled = move |dx| {
        aot.set_dx(Length(dx));
        Ok(aot.get_mapped_x())
    };
    let dynamic = move |dx| {
        interpreted.set("dx", Length(dx).into())?;
        let Value::Length(value) = interpreted.get("mapped-x")? else {
            return Err("mapped-x must be a length".into());
        };
        Ok(value)
    };
    if std::env::var_os("XRACK_BENCH_INTERPRETER_FIRST").is_some_and(|value| value == "1") {
        run("interpreter", dynamic)?;
        run("AOT", compiled)?;
    } else {
        run("AOT", compiled)?;
        run("interpreter", dynamic)?;
    }
    Ok(())
}
