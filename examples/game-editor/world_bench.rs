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
    /// Benchmark native authoring pages instead of baked render content.
    #[arg(long,value_parser=clap::value_parser!(u32).range(4097..=262144))]
    scene_objects: Option<u32>,
    /// Save the tested indexed scene at a new path for inspection.
    #[arg(long, requires = "scene_objects")]
    scene_out: Option<std::path::PathBuf>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Options {
        side,
        radius,
        compare,
        scene_objects,
        scene_out,
    } = Options::parse();
    if let Some(count) = scene_objects {
        let dir = tempfile::tempdir()?;
        let path = scene_out.unwrap_or_else(|| dir.path().join("benchmark.xrscene"));
        return native_scene(count, &path);
    }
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

fn native_scene(count: u32, path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    use xrack::game::{
        map::{MapFile, SceneArchive, WorldMap},
        scene::SceneTransform,
    };
    if path.extension().is_none_or(|e| e != "xrscene") {
        return Err("Use an .xrscene output path".into());
    }
    let mut scene = WorldMap::new_scene()?;
    let start = Instant::now();
    scene.place_many_3d((0..count).map(|i| {
        let cell = i / 64;
        let x = (f64::from(cell % 64) - 32.) * CELL_METERS + f64::from(i % 8) * 8. + 0.125;
        let z = (f64::from(cell / 64) - 16.) * CELL_METERS + f64::from(i % 64 / 8) * 8. + 0.375;
        (
            "building",
            None,
            SceneTransform {
                yaw: f64::from(i % 360),
                ..SceneTransform::at([x, 0., z])
            },
        )
    }))?;
    let create = start.elapsed();
    let save = Instant::now();
    MapFile::new(path).save(&scene)?;
    let save = save.elapsed();
    let bytes = std::fs::metadata(path)?.len();
    let start = Instant::now();
    let mut archive = SceneArchive::open(path)?;
    let open = start.elapsed();
    assert_eq!(archive.object_count(), count as usize);
    let pages = archive.pages().len();
    let first = archive.pages()[0].cell;
    let page_bytes = archive.pages()[0].bytes();
    let start = Instant::now();
    let rows = archive.read_cell(first)?;
    let fetch = start.elapsed();
    assert_eq!(rows[0].id, 1);
    assert_eq!(rows.len(), 64);
    let start = Instant::now();
    let reopened = archive.load()?;
    let load = start.elapsed();
    assert_eq!(reopened, scene);
    let temp = tempfile::tempdir()?;
    let staged = temp.path().join("edit.xrscene");
    std::fs::copy(path, &staged)?;
    let start = Instant::now();
    let (mut session, mut patch) = MapFile::open_cells(&staged, &[first])?;
    let checkout = start.elapsed();
    assert_eq!(patch.objects.len(), rows.len());
    let change = Instant::now();
    patch.translate_3d(&[1], [0.25, 0.5, 0.125])?;
    session.save(&patch)?;
    let commit = change.elapsed();
    let appended = session.cell_session().unwrap().last_write_bytes();
    assert_eq!(std::fs::metadata(&staged)?.len(), bytes + appended as u64);
    scene.translate_3d(&[1], [0.25, 0.5, 0.125])?;
    assert_eq!(SceneArchive::open(&staged)?.load()?, scene);
    println!(
        "objects,pages,file_bytes,create_ms,save_ms,index_us,cell_rows,cell_bytes,cell_us,load_ms,checkout_us,move_and_save_us,appended_bytes"
    );
    println!(
        "{count},{pages},{bytes},{},{},{},{},{page_bytes},{},{},{},{},{appended}",
        create.as_millis(),
        save.as_millis(),
        open.as_micros(),
        rows.len(),
        fetch.as_micros(),
        load.as_millis(),
        checkout.as_micros(),
        commit.as_micros()
    );
    Ok(())
}
