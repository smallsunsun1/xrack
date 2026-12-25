//! Compare steady extraction and full reconciliation on identical scenes.
use projection_fixtures::{Projection, TestResult};
use std::time::{Duration, Instant};
use xrack::{
    Component,
    engine::Model,
    layout::Interaction,
    runtime::scene3d::Transform3D,
    scene3d::{Point3D, Vector3D},
};

#[test]
#[ignore = "writes CSV and final images to XRACK_ENGINE_PROFILE"]
fn benchmark_projection() -> TestResult {
    let path = std::env::var_os("XRACK_ENGINE_PROFILE")
        .ok_or("set XRACK_ENGINE_PROFILE to an output directory")?;
    let Projection {
        mut runtime,
        ids,
        mut renderer,
        app,
    } = projection_fixtures::dense_projection()?;
    use std::io::Write;
    let path = std::path::PathBuf::from(path);
    std::fs::create_dir_all(&path)?;
    runtime.set_profiling(true);
    runtime.configure_renderer(&mut renderer)?;
    let mut out = std::fs::File::create_new(path.join("projection.csv"))?;
    writeln!(
        out,
        "mode,round,frame,extract_ns,submit_us,actor_bytes,gpu_ns"
    )?;
    let mut last_gpu = 0;
    for round in 1..=3 {
        for force in if round == 2 {
            [false, true]
        } else {
            [true, false]
        } {
            let mode = if force { "reconcile" } else { "incremental" };
            for f in 0..76 {
                let i = 45000;
                runtime
                    .app
                    .world
                    .get_mut::<Model>(ids[i])
                    .unwrap()
                    .transform = Transform3D::from_trs(
                    Point3D::new((f as f64 * 0.13).sin(), 0., 1.),
                    xrack::Quaternion3D::IDENTITY,
                    Vector3D::new(0.2, 0.2, 0.2),
                );
                if force {
                    runtime.render.invalidate();
                }
                let mut sample = runtime.step()?;
                let start = std::time::Instant::now();
                let image = renderer.snapshot(
                    &app.render_shared(),
                    960,
                    800,
                    10.,
                    &Interaction::default(),
                )?;
                let elapsed = start.elapsed().as_micros();
                sample.capture_graphics(&mut renderer, &runtime.render);
                if f >= 16 {
                    let graphics = sample.graphics.as_ref().unwrap();
                    let actor_bytes = graphics
                        .batches
                        .iter()
                        .map(|(_, _, s)| s.actor_bytes)
                        .sum::<u64>();
                    let gpu = graphics
                        .viewports
                        .as_ref()
                        .and_then(|v| v.gpu.as_ref())
                        .filter(|g| !g.truncated && g.frame > last_gpu)
                        .map(|g| {
                            last_gpu = g.frame;
                            g.views.iter().map(|v| v.gpu_nanos).sum::<u64>().to_string()
                        })
                        .unwrap_or_default();
                    writeln!(
                        out,
                        "{mode},{round},{f},{},{elapsed},{actor_bytes},{gpu}",
                        sample.extraction.as_nanos()
                    )?;
                }
                if f == 75 {
                    image.write_png(std::fs::File::create_new(
                        path.join(format!("{mode}-{round}.png")),
                    )?)?;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn moving_shards() -> TestResult {
    let mut incremental = Duration::ZERO;
    let mut full = Duration::ZERO;
    let (projected, reused) =
        projection_fixtures::moving_shards(|world, app, alpha, limits, force| {
            let start = Instant::now();
            let sample = world.extract(&app.world, app.time(), alpha, limits)?;
            if force {
                full += start.elapsed();
            } else {
                incremental += start.elapsed();
            }
            Ok(sample)
        })?;
    eprintln!(
        "moving-shards actors=4096 frames=24 inspected={projected} reused={reused} extract_us={} reconcile_us={}",
        incremental.as_micros(),
        full.as_micros()
    );
    Ok(())
}
