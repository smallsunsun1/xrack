//! Reproducible headless storage, loading, ECS and render extraction test.
//! There is no GPU submission in this executable.
use clap::Parser;
use std::time::{Duration, Instant};
use xrack::{
    ecs::Registry,
    engine::{CompiledWorld, GameRuntime, RenderAsset},
    game::{
        GameApp,
        content::{
            Snapshot,
            geometry::{Geometry, Vertex},
            studio::Project,
        },
        partition::{CELL_METERS, StreamingSource},
    },
    scene3d::Mesh3D,
};

#[derive(Parser)]
struct Options {
    #[arg(long,default_value_t=125,value_parser=clap::value_parser!(u16).range(5..=125))]
    side: u16,
    #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u8).range(0..=24))]
    radius: u8,
    /// Compare one and 32 cells per worker in both orders on the same data.
    #[arg(long)]
    compare: bool,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Options {
        side,
        radius,
        compare,
    } = Options::parse();
    if u16::from(radius) * 4 + 2 > side {
        return Err("need room for two disjoint neighborhoods".into());
    }
    let dir = tempfile::tempdir()?;
    let base = Snapshot::open(dir.path())?;
    let mut edit = base.edit();
    let mut district = Project::default().district;
    district.density = 100;
    let start = Instant::now();
    for (key, mesh) in [(1, Mesh3D::Box), (2, Mesh3D::Sphere)] {
        let vertices = mesh
            .vertices()
            .iter()
            .map(|v| Vertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
            })
            .collect::<Vec<_>>();
        let (_, compiled) = Geometry::compile(base.cache(), "benchmark", &vertices)?;
        edit.bind_geometry(key, compiled.blob)?;
    }
    for i in 0..u32::from(side).pow(2) {
        let cell = [(i % u32::from(side)) as i64, (i / u32::from(side)) as i64];
        let mut rows = district.generate(cell, i + 1)?;
        rows.truncate(64);
        assert_eq!(rows.len(), 64);
        edit.set(cell, rows)?;
    }
    let world = edit.commit()?;
    drop(edit);
    let bake = start.elapsed();
    let total = world.cells().iter().map(|c| c.objects.len()).sum::<usize>();
    assert_eq!(total, (side as usize).pow(2) * 64);
    let first = world.cells()[0].objects[0];
    println!("world_m,cells,objects,source_bytes,bake_ms");
    println!(
        "{},{},{},{},{}",
        CELL_METERS * f64::from(side),
        world.cells().len(),
        total,
        world.cells().iter().map(|e| e.payload.bytes).sum::<u64>(),
        bake.as_millis()
    );
    drop(world);
    let open = Instant::now();
    let store = CompiledWorld::new(Snapshot::open(dir.path())?);
    println!("open_index_us,{}", open.elapsed().as_micros());
    let workloads: &[usize] = if compare { &[1, 32, 32, 1] } else { &[32] };
    println!(
        "group,position,expected_cells,loaded_cells,active,render_slots,batches,worker_bytes,wait_ms,steps,unchanged_scanned,peak_tick_us"
    );
    for &group in workloads {
        let mut stage = store.regions(Registry::default(), 256 << 20, 4);
        stage.set_load_group_size(group);
        stage.budget.launches = 128;
        stage.budget.mounts = 128;
        let mut runtime = GameRuntime::with_stage(GameApp::new(Duration::from_millis(20))?, stage);
        runtime.set_profiling(true);
        store.register(&mut runtime.render, |_, data| {
            let geom = Geometry::decode(data).map_err(|e| e.to_string())?;
            Ok(
                RenderAsset::geometry(store.snapshot().cache(), &geom, 64 << 20, 1.)?
                    .capacity(4096),
            )
        })?;
        let radius_i = i64::from(radius);
        let expected = (2 * radius_i + 1).pow(2) as usize;
        for center in [radius_i, i64::from(side) - 1 - radius_i] {
            runtime.stage.sources = vec![StreamingSource {
                center: [center, center],
                full: radius,
                reduced: radius,
                background: radius,
                retain: radius,
            }];
            let now = Instant::now();
            let mut steps = 0;
            let mut peak = 0;
            loop {
                let begin = Instant::now();
                let report = runtime.step()?;
                peak = peak.max(begin.elapsed().as_micros());
                steps += 1;
                if report.streaming.failed > 0 {
                    return Err("cell job failed".into());
                }
                if report.streaming.cells == expected
                    && report.streaming.waiting == 0
                    && runtime.stage.cell([center, center]).is_some()
                    && runtime.resolve_placement(first).is_some() == (center == radius_i)
                {
                    break;
                }
                if now.elapsed() > Duration::from_secs(120) {
                    return Err("stream timeout".into());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let stable = runtime.step()?;
            let slots = runtime.render.references(1) + runtime.render.references(2);
            assert_eq!(stable.render.visible, expected * 64);
            assert_eq!(slots, expected * 64);
            assert_eq!(stable.render.inspected, 0);
            println!(
                "{group},{center},{expected},{},{},{slots},{},{},{},{steps},{},{peak}",
                stable.streaming.cells,
                stable.entities,
                stable.render.batches,
                stable.cache.resident_bytes,
                now.elapsed().as_millis(),
                stable.render.inspected
            );
        }
        runtime.shutdown()?;
        assert_eq!(runtime.render.batches().count(), 0);
    }
    Ok(())
}
