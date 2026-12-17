//! End-to-end engine regressions using the existing native viewport fixture.
use custom_render_ui::SceneExtensionProbe;
use std::task::Poll;
use xrack::{
    Component, Value, ViewRay3D,
    layout::Interaction,
    renderer::{Renderer, gpu_world::*},
    scene3d::{Point3D, Vector3D},
};
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn fixture(key: &str, capacity: u32) -> Result<GpuWorld, String> {
    scene_fixture(key, capacity, true, [255; 4])
}
fn scene_fixture(
    key: &str,
    capacity: u32,
    meshlets: bool,
    texel: [u8; 4],
) -> Result<GpuWorld, String> {
    let vertices = [
        [-1., -1.],
        [1., -1.],
        [1., 1.],
        [-1., -1.],
        [1., 1.],
        [-1., 1.],
    ]
    .map(|[x, y]| Vertex {
        position: [x, y, 0.],
        normal: [0., 0., 1.],
        uv: [x * 0.5 + 0.5, y * 0.5 + 0.5],
        bones: [0; 8],
        weights: [1., 0., 0., 0., 0., 0., 0., 0.],
    })
    .to_vec();
    let batch = Batch {
        vertices,
        capacity,
        skin: Skin::Baked {
            joints: 1,
            palette: vec![
                Joint::default(),
                Joint {
                    translation: [0., 0., 0.25],
                    ..Default::default()
                },
            ],
        },
        texture: VirtualTexture {
            side: 1,
            edge: 1,
            slots: 2,
            uploads_per_frame: 1,
            root: texel.to_vec(),
        },
        volume: Volume {
            origin: [-4.; 3],
            spacing: 1.,
            size: [9; 3],
            bounces: 2,
            reflectance: 0.75,
        },
    };
    GpuWorld::register_scene(
        key,
        batch,
        GpuScene {
            meshlets,
            ..Default::default()
        },
        |_| Ok(None),
    )
}
fn ray(x: f64) -> ViewRay3D {
    ViewRay3D {
        origin: Point3D::new(x, 0., 5.),
        direction: Vector3D::new(0., 0., -1.),
        near_distance: 0.,
        far_distance: 20.,
        valid: true,
    }
}

#[test]
fn gpu_picking_uses_the_sampled_pose_and_native_shadows_change_pixels() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let world = fixture("engine/pick", 8)?;
    let mut app = SceneExtensionProbe::new();
    app.set_extensions(vec![world.name().into()]);
    app.set_world_shadows(true);
    let draw = |app: &SceneExtensionProbe| {
        renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())
    };
    let mut draw = draw;
    let actor = |x| Actor {
        position: [x, 0., 1.25],
        scale: 0.23,
        radius: 1.6,
        samples: 2,
        fps: 1.,
        ..Default::default()
    };
    let mut frame = Frame {
        actors: vec![actor(0.75), actor(-0.75)],
        ambient: [1.; 3],
        ..Default::default()
    };
    world.submit(frame.clone())?;
    let plain = draw(&app)?;
    world.set_native_shadows(true)?;
    let cast = draw(&app)?;
    assert!(
        world.statistics().last_error.is_none(),
        "{:?}",
        world.statistics()
    );
    assert!(cast.rgba != plain.rgba, "missing native shadow");
    assert_eq!(world.statistics().native_shadow_casters, 2);
    world.set_native_shadows(false)?;
    assert!(draw(&app)?.rgba == plain.rgba);
    world.set_native_shadows(true)?;
    frame.seconds = 1.;
    world.submit(frame)?;
    let ticket = world.pick(ray(0.75), &[])?;
    let ignored = world.pick(ray(0.75), &[0])?;
    let empty = world.pick(ray(0.), &[])?;
    assert!(world.pick(Default::default(), &[]).is_err());
    assert!(world.pick(ray(0.), &[99]).is_err());
    assert!(ticket.poll().is_pending());
    let _ = draw(&app)?;
    let Poll::Ready(Ok(Some(hit))) = ticket.poll() else {
        return Err("GPU pick did not complete".into());
    };
    assert_eq!(hit.actor, 0);
    assert!(
        (hit.distance - (5. - 1.25 - 0.25 * 0.23)).abs() < 0.0001,
        "{hit:?}"
    );
    assert!(matches!(ignored.poll(), Poll::Ready(Ok(None))));
    assert!(matches!(empty.poll(), Poll::Ready(Ok(None))));
    world.submit(Frame::default())?;
    let no_casters = draw(&app)?;
    assert_eq!(world.statistics().native_shadow_casters, 0);
    assert!(no_casters.rgba != cast.rgba);
    Ok(())
}

use std::time::Duration;
use xrack::{
    ecs::{Entity, Registry, World},
    engine::{
        CellContent, CellObject, FrameSample, GameRuntime, MemoryLimits, Model, RegionSource,
        Regions, RenderStyle, SceneHit, WorldStage,
    },
    game::{
        GameApp,
        navigation::NavGrid,
        partition::{
            Cell, PersistentId, Resolution, StreamingSource, WorldPartition, WorldPosition,
        },
        physics::{Body, BodyMode, PhysicsBridge, Shape},
        terrain::{Surface, Terrain},
        transform::LocalTransform,
    },
    runtime::{SceneToken, scene3d::Transform3D},
};
const DT: Duration = Duration::from_millis(20);
fn model() -> Model {
    Model {
        prefab: 7,
        transform: Transform3D::IDENTITY,
    }
}
fn register(
    runtime: &mut xrack::engine::RenderWorld,
    prefix: &'static str,
    capacity: u32,
) -> Result<(), String> {
    runtime.register(7, move |index| {
        fixture(&format!("{prefix}/{index}"), capacity)
    })
}

#[test]
fn ecs_to_gpu_sparse_frames_unified_hit_order_and_resource_release() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut runtime = GameRuntime::new(GameApp::new(DT)?);
    register(&mut runtime.render, "engine/sparse", 2)?;
    runtime.set_profiling(true);
    let parent = runtime.app.world.spawn((LocalTransform::at(0., 0., 0.),));
    let id = runtime.app.world.spawn((
        LocalTransform::at(0., 0., 1.),
        model(),
        RenderStyle {
            radius: 1.5,
            tint: [1., 0., 0.],
            ..Default::default()
        },
    ));
    runtime.app.world.set_parent(id, Some(parent))?;
    runtime.app.schedule.read("inspect", &[], |_, _| {});
    let mut app = SceneExtensionProbe::new();
    app.set_world_shadows(true);
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SceneExtensionProbe")?;
    live.set("world-shadows", Value::Bool(true))?;
    let render = |runtime: &mut GameRuntime,
                  renderer: &mut Renderer,
                  app: &mut SceneExtensionProbe,
                  delta| {
        runtime.frame(delta, renderer, |renderer, names| {
            app.set_extensions(names.clone());
            live.set("extensions", Value::StringList(names))
                .map_err(|e| e.to_string())?;
            let a = renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
            let b =
                renderer.snapshot(&live.render_shared(), 96, 80, 1., &Interaction::default())?;
            assert!(a.rgba == b.rgba);
            Ok(a)
        })
    };
    let (a, initial) = render(&mut runtime, &mut renderer, &mut app, DT)?;
    assert_eq!(initial.render.inserted, 1);
    assert_eq!(initial.systems[0].name, "inspect");
    assert_eq!(
        initial.graphics.as_ref().unwrap().batches[0].2.actor_bytes,
        80
    );
    assert!(initial.memory.atlas_bytes > 0);
    assert_eq!(runtime.render.references(7), 1);
    let node = app.render_shared();
    let view = node.child_at(0).ok_or("missing viewport")?;
    let Some(Value::SceneObjects(native)) = view.properties.get("model") else {
        return Err("missing native scene model".into());
    };
    let mut foreground = runtime.render.pick(ray(0.), Some(native), None)?;
    let (_, stable) = render(&mut runtime, &mut renderer, &mut app, Duration::ZERO)?;
    assert_eq!(stable.render.inspected, 0);
    assert!(
        matches!(runtime.render.poll_pick(&runtime.app.world,&mut foreground),Poll::Ready(Ok(Some(SceneHit::Entity{entity,..}))) if entity==id)
    );
    runtime
        .app
        .world
        .get_mut::<RenderStyle>(id)
        .unwrap()
        .pickable = false;
    render(&mut runtime, &mut renderer, &mut app, DT)?;
    let mut through = runtime.render.pick(ray(0.), Some(native), None)?;
    render(&mut runtime, &mut renderer, &mut app, Duration::ZERO)?;
    assert!(
        matches!(runtime.render.poll_pick(&runtime.app.world,&mut through),Poll::Ready(Ok(Some(SceneHit::Native{hit,..}))) if hit.object_id=="center")
    );
    runtime
        .app
        .world
        .insert(parent, LocalTransform::at(1.7, 0., 0.))
        .unwrap();
    let (moved, edit) = render(&mut runtime, &mut renderer, &mut app, DT + DT / 2)?;
    assert_ne!(a.rgba, moved.rgba);
    assert_eq!(edit.render.updated, 1);
    assert_eq!(
        edit.graphics.as_ref().unwrap().batches[0].2.actor_bytes,
        160
    );
    let (between, tween) = render(&mut runtime, &mut renderer, &mut app, DT / 4)?;
    assert_eq!(tween.step.steps, 0);
    assert_eq!(tween.render.updated, 1);
    assert!(between.rgba != moved.rgba);
    let mut ticket = runtime.render.pick(ray(0.), None, None)?;
    runtime.app.world.despawn(id);
    let replacement = runtime.app.world.spawn((model(),));
    let (_, changed) = render(&mut runtime, &mut renderer, &mut app, DT)?;
    assert_eq!((changed.render.removed, changed.render.inserted), (1, 1));
    assert!(matches!(
        runtime.render.poll_pick(&runtime.app.world, &mut ticket),
        Poll::Ready(Err(_))
    ));
    assert_ne!(replacement, id);
    assert!(runtime.render.slot(id).is_none());
    let mut frames = vec![];
    let mut systems = vec![];
    let mut commands = vec![];
    runtime
        .history
        .export(&mut frames, &mut systems, &mut commands)?;
    assert!(runtime.history.slowest_cpu().is_some());
    assert_eq!(runtime.history.samples().len(), 7);
    assert!(String::from_utf8_lossy(&systems).contains("inspect"));
    assert_eq!(String::from_utf8_lossy(&frames).lines().count(), 8);
    if let Some(path) = std::env::var_os("IRONWOOD_CAPTURE") {
        let folder = std::path::PathBuf::from(path);
        for (name, table) in [
            ("frames.csv", frames),
            ("systems.csv", systems),
            ("gpu-passes.csv", commands),
        ] {
            std::fs::write(folder.join(name), table)?;
        }
    }
    runtime.history.set_capacity(2);
    assert_eq!(runtime.history.samples().len(), 2);
    assert_eq!(
        runtime.history.samples().next_back().unwrap().frame,
        changed.frame
    );
    let mut csv = vec![];
    FrameSample::csv_header(&mut csv)?;
    initial.write_csv(&mut csv)?;
    edit.write_csv(&mut csv)?;
    let contents = String::from_utf8(csv)?;
    assert_eq!(contents.lines().count(), 3);
    assert!(contents.lines().all(|s| s.split(',').count() == 41));
    if let Some(path) = std::env::var_os("IRONWOOD_CAPTURE") {
        std::fs::write(
            std::path::PathBuf::from(path).join("engine-sparse.csv"),
            contents,
        )?;
    }
    runtime.app.world.despawn(replacement);
    let end = runtime.step()?;
    assert_eq!(end.render.released, 1);
    assert_eq!(renderer.world_texture_usage().resident_bytes, 0);
    assert!(runtime.render.extensions().is_empty());
    runtime.shutdown()?;
    assert!(runtime.advance(DT).is_err());
    Ok(())
}

#[test]
fn render_projection_handles_one_hundred_thousand_entities_and_sparse_mutation() -> TestResult {
    let mut runtime = GameRuntime::new(GameApp::new(DT)?);
    register(&mut runtime.render, "engine/dense", 25000)?;
    let mut ids = Vec::new();
    for i in 0..100_000 {
        ids.push(runtime.app.world.spawn((Model {
            transform: LocalTransform::at(if i == 88000 { 0. } else { 100. + i as f64 }, 0., 0.).0,
            ..model()
        },)));
    }
    let sample = runtime.step()?;
    assert_eq!((sample.render.visible, sample.render.batches), (100000, 4));
    assert_eq!(runtime.render.slot(ids[88000]).unwrap().batch, 3);
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    app.set_extensions(runtime.render.extensions());
    let mut draw = || renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default());
    let visible = draw()?;
    for _ in 0..5 {
        draw()?;
    }
    let stats = runtime.render.statistics();
    assert!(
        stats
            .iter()
            .all(|(_, _, s)| s.last_error.is_none() && s.draws != 0),
        "{stats:?}"
    );
    assert_eq!(stats.iter().map(|(_, _, s)| s.visible).sum::<u32>(), 1);
    let before = stats.iter().map(|(_, _, s)| s.actor_bytes).sum::<u64>();
    assert_eq!(before, 100000 * 80);
    runtime
        .app
        .world
        .get_mut::<Model>(ids[88000])
        .unwrap()
        .transform = LocalTransform::at(20., 0., 0.).0;
    let edit = runtime.step()?;
    let empty = draw()?;
    assert!(visible.rgba != empty.rgba);
    let after = runtime
        .render
        .statistics()
        .iter()
        .map(|(_, _, s)| s.actor_bytes)
        .sum::<u64>();
    assert_eq!(
        (edit.render.inspected, edit.render.updated, after - before),
        (1, 1, 80)
    );
    assert_eq!(runtime.step()?.render.inspected, 0);
    // A separate frame keeps every actor inside the camera, with no
    // dependence on CPU scene nodes or the native row limit.
    for (i, &id) in ids.iter().enumerate() {
        let x = ((i % 400) as f64 + 0.5) / 100. - 2.;
        let y = ((i / 400) as f64 + 0.5) / 80. - 1.5625;
        runtime.app.world.get_mut::<Model>(id).unwrap().transform = Transform3D::from_trs(
            Point3D::new(x, y, 0.),
            xrack::Quaternion3D::IDENTITY,
            Vector3D::new(0.0045, 0.0045, 0.0045),
        );
    }
    let dense = runtime.step()?;
    assert_eq!(dense.render.updated, 100000);
    let all = draw()?;
    assert!(all.rgba != empty.rgba);
    for _ in 0..5 {
        draw()?;
    }
    assert_eq!(
        runtime
            .render
            .statistics()
            .iter()
            .map(|(_, _, s)| s.visible)
            .sum::<u32>(),
        100000
    );
    // Optional repeatable matched benchmark, using the same bindings for
    // both full extraction and change-driven extraction.
    if let Some(path) = std::env::var_os("XRACK_ENGINE_PROFILE") {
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
    }
    eprintln!(
        "100k projection: first {:?}, single row {:?}, device bytes {before} -> {after}",
        sample.extraction, edit.extraction
    );
    Ok(())
}

struct Source;
impl RegionSource for Source {
    type Payload = Cell;
    fn bytes(&self, _: Cell) -> usize {
        4096
    }
    fn load(&self, cell: Cell, token: SceneToken) -> Result<Cell, String> {
        if !token.is_alive() {
            return Err("expired".into());
        }
        Ok(cell)
    }
    fn mount(&self, cell: Cell, data: &Cell, token: SceneToken) -> Result<CellContent, String> {
        assert_eq!(&cell, data);
        assert!(token.is_alive());
        let mut nav = NavGrid::new([0., 0.], [17, 17], 8.).ok_or("nav grid")?;
        nav.block_disc([8., 8.], 2.);
        let terrain =
            Terrain::sample([4, 4], 100, |_| 25, |_| Surface::Grass).map_err(|e| e.to_string())?;
        Ok(CellContent {
            terrain: Some(terrain),
            navigation: Some(nav),
            objects: vec![CellObject {
                local: LocalTransform::at(0., -1., 0.).0,
                model: Some((model(), RenderStyle::default())),
                body: Some(Body::new(
                    BodyMode::Fixed,
                    Shape::Box(Vector3D::new(2., 0.1, 2.)),
                )),
                ..Default::default()
            }],
            ..Default::default()
        })
    }
    fn wake(&self, w: &mut World, id: Entity, _: PersistentId, _: &CellContent) {
        assert!(
            w.insert(id, model()).is_ok(),
            "failed to restore streamed render model"
        );
    }
}
fn at(x: i64) -> StreamingSource {
    StreamingSource {
        center: [x, 0],
        full: 0,
        reduced: 0,
        background: 0,
        retain: 0,
    }
}

#[test]
fn streaming_physics_navigation_and_render_residency_share_one_lifetime() -> TestResult {
    let mut p = WorldPartition::new("engine-regression");
    for i in 0..100_000 {
        p.insert(
            PersistentId(i + 1),
            WorldPosition::new([i as i64, 0], [1., 0., 1.])?,
            Default::default(),
        )?;
    }
    p.seal()?;
    let mut regions = Regions::new(p, Registry::default(), Source, 8192, 2);
    regions.sources = vec![at(0)];
    let mut runtime = GameRuntime::with_stage(
        GameApp::with_host(DT, PhysicsBridge::new(Vector3D::default(), DT)?)?,
        regions,
    );
    register(&mut runtime.render, "engine/cell", 8)?;
    let wait = |rt: &mut GameRuntime<PhysicsBridge, Regions<Source>>, count| -> TestResult {
        for _ in 0..150 {
            let report = rt.step()?;
            assert_eq!(report.streaming.catalog, 100_000);
            if report.streaming.cells == count && report.streaming.waiting == 0 {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Err("cell loading timed out".into())
    };
    wait(&mut runtime, 1)?;
    let first = runtime.stage.token([0, 0]).unwrap();
    let Resolution::Active(player) = runtime.stage.partition.resolve(PersistentId(1)) else {
        return Err("root missing".into());
    };
    assert_eq!(runtime.app.host.body_count(), 1);
    assert_eq!(runtime.render.references(7), 2);
    assert_eq!(
        runtime
            .stage
            .cell([0, 0])
            .unwrap()
            .terrain
            .as_ref()
            .unwrap()
            .elevation([0., 0.]),
        0.25
    );
    runtime
        .app
        .world
        .insert(player, LocalTransform::at(129., 0., 0.))
        .unwrap();
    assert_eq!(runtime.step()?.streaming.blocked, 1);
    runtime.stage.sources.push(at(1));
    wait(&mut runtime, 2)?;
    runtime
        .app
        .world
        .insert(player, LocalTransform::at(136., 0., 8.))
        .unwrap();
    assert_eq!(runtime.step()?.streaming.blocked, 1);
    assert_eq!(runtime.app.host.body_count(), 2);
    runtime.stage.sources = vec![at(1)];
    wait(&mut runtime, 1)?;
    assert!(!first.is_alive() && !runtime.app.world.contains(player));
    assert_eq!(runtime.app.host.body_count(), 1);
    assert_eq!(runtime.stage.usage().pinned_bytes, 4096);
    let fixed = runtime.stage.static_entities([1, 0])[0];
    runtime.stage.rebase(&mut runtime.app.world, [1, 0])?;
    assert_eq!(
        runtime
            .app
            .world
            .get::<LocalTransform>(fixed)
            .unwrap()
            .0
            .origin()
            .x,
        0.
    );
    runtime.stage.sources = vec![at(0)];
    wait(&mut runtime, 1)?;
    let Resolution::Active(reloaded) = runtime.stage.partition.resolve(PersistentId(1)) else {
        return Err("not restored".into());
    };
    assert_ne!(player, reloaded);
    assert!(runtime.render.slot(reloaded).is_some());
    let owner = runtime.stage.token([0, 0]).unwrap();
    runtime.shutdown()?;
    assert_eq!(runtime.app.host.body_count(), 0);
    assert_eq!(runtime.stage.partition.active_len(), 0);
    assert!(!owner.is_alive() && runtime.app.world.is_empty());
    Ok(())
}

#[test]
fn admission_pause_and_recovery_leave_last_valid_projection_intact() -> TestResult {
    let mut runtime = GameRuntime::new(GameApp::new(DT)?);
    register(&mut runtime.render, "engine/admission", 1)?;
    let first = runtime.app.world.spawn((model(),));
    let sample = runtime.step()?;
    let limits = MemoryLimits {
        gpu_bytes: sample.memory.atlas_bytes + sample.memory.buffer_bytes,
        ..Default::default()
    };
    runtime.set_limits(limits)?;
    let second = runtime.app.world.spawn((model(),));
    assert!(runtime.step().is_err());
    assert!(runtime.render.slot(first).is_some());
    assert!(runtime.render.slot(second).is_none());
    assert_eq!(runtime.render.extensions().len(), 1);
    runtime.set_limits(MemoryLimits::default())?;
    assert_eq!(runtime.step()?.render.inserted, 1);
    assert_eq!(runtime.render.extensions().len(), 2);
    let before = runtime.app.time().tick;
    runtime.pause(true);
    runtime.advance(Duration::from_secs(10))?;
    assert_eq!(runtime.app.time().tick, before);
    assert_eq!(runtime.step()?.time.tick, before + 1);
    runtime.pause(false);
    runtime.app.set_max_steps(2);
    let r = runtime.advance(DT * 5)?;
    assert_eq!(r.step.steps, 2);
    assert_eq!(r.step.dropped, DT * 3);
    Ok(())
}

#[test]
fn ordinary_mesh_layer_filter_and_camera_pick_share_the_same_rows() -> TestResult {
    use xrack::{
        Color,
        engine::native_model,
        scene3d::{Mesh3D, SceneObject},
    };
    let mut rt = GameRuntime::new(GameApp::new(DT)?);
    rt.render.register_rigid(
        9,
        "engine/rigid",
        Mesh3D::Box,
        256,
        Volume {
            origin: [-2.; 3],
            size: [5; 3],
            spacing: 1.,
            reflectance: 0.4,
            bounces: 1,
        },
    )?;
    let mut original =
        SceneObject::cuboid("placed", [0., 0., 1.], [0.5; 3], [0.; 3], Color(0xff4422ff))
            .ok_or("box")?;
    original.layers = 2;
    let (object, style) = native_model(9, &original)?;
    let id = rt.app.world.spawn((object, style));
    rt.render.set_layer_mask(Some(1));
    assert_eq!(rt.step()?.render.visible, 0);
    rt.render.set_layer_mask(Some(2));
    assert_eq!(rt.step()?.render.visible, 1);
    assert!(rt.render.unregister(9).is_err());
    let mut hidden = rt.render.pick(ray(0.), None, Some(1))?;
    let mut shown = rt.render.pick(ray(0.), None, Some(2))?;
    let mut ui = SceneExtensionProbe::new();
    ui.set_actor(false);
    let mut gpu = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    rt.frame(DT, &mut gpu, |gpu, names| {
        ui.set_extensions(names);
        gpu.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())
    })?;
    assert!(matches!(
        rt.render.poll_pick(&rt.app.world, &mut hidden),
        Poll::Ready(Ok(None))
    ));
    let Poll::Ready(Ok(Some(hit))) = rt.render.poll_pick(&rt.app.world, &mut shown) else {
        return Err("missing native placement".into());
    };
    assert!((hit.distance() - 3.75).abs() < 0.0001);
    assert!(matches!(hit,SceneHit::Entity{entity,..} if entity==id));
    rt.app.world.get_mut::<RenderStyle>(id).unwrap().visible = false;
    assert_eq!(rt.step()?.render.removed, 1);
    rt.render.unregister(9)?;
    let stretched = SceneObject::cuboid("bad", [0.; 3], [1., 2., 3.], [0.; 3], Color(0xffffffff))
        .ok_or("bad box")?;
    assert!(native_model(9, &stretched).is_err());
    Ok(())
}

#[test]
fn linked_voxels_share_light_across_batches_and_retire_in_the_same_frame() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let receiver = fixture("engine/link-receiver", 4)?;
    let source = fixture("engine/link-emitter", 4)?;
    assert!(receiver.set_voxel_lod(1).is_err());
    let before = receiver.reservation();
    assert!(receiver.set_light_group(Some(" ")).is_err());
    receiver.set_light_group(Some("indoor"))?;
    source.set_light_group(Some("indoor"))?;
    assert_eq!(
        receiver.reservation().buffer_bytes - before.buffer_bytes,
        9 * 9 * 9 * 4
    );
    let lighting = Frame {
        actors: vec![Actor {
            radius: 1.5,
            ..Default::default()
        }],
        indirect_gain: 1.,
        ..Default::default()
    };
    let receiver_binding = Instance {
        voxelize: false,
        ..Default::default()
    };
    receiver.submit_scene(lighting.clone(), vec![receiver_binding])?;
    let emitter = |x| Actor {
        position: [x, 0., 1.],
        scale: 0.15,
        radius: 1.5,
        ..Default::default()
    };
    let emitting = Instance {
        emission: [16., 0., 0.],
        ..Default::default()
    };
    source.submit_scene(
        Frame {
            actors: vec![emitter(1.)],
            ..Default::default()
        },
        vec![emitting],
    )?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SceneExtensionProbe")?;
    live.set("actor", Value::Bool(false))?;
    let mut draw = |names: Vec<String>| -> TestResult<Vec<u8>> {
        app.set_extensions(names.clone());
        live.set("extensions", Value::StringList(names))?;
        let a = renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
        let b = renderer.snapshot(&live.render_shared(), 96, 80, 1., &Interaction::default())?;
        assert!(a.rgba == b.rgba);
        Ok(a.rgba)
    };
    let one = || vec![receiver.name().to_string()];
    let pair = || vec![receiver.name().to_string(), source.name().to_string()];
    let dark = draw(one())?;
    let lit = draw(pair())?;
    let center = (40 * 96 + 48) * 4;
    assert!(
        lit[center] > dark[center] + 10,
        "{:?} {:?}",
        receiver.statistics(),
        source.statistics()
    );
    assert_eq!(lit[center + 1], dark[center + 1]);
    let stats = receiver.statistics();
    assert_eq!(stats.light_peers, 1);
    assert!(receiver.set_light_group(None).is_err());
    let mut reverse = pair();
    reverse.reverse();
    assert!(draw(reverse)? == lit);
    assert_eq!(stats.light_merges, receiver.statistics().light_merges);
    source.update_actor(0, emitter(8.), emitting)?;
    assert!(draw(pair())? == dark);
    source.update_actor(0, emitter(1.), emitting)?;
    assert!(draw(pair())? == lit);
    assert!(draw(one())? == dark);
    assert_eq!(receiver.statistics().light_peers, 0);

    let ranges = [MaterialRange {
        mesh: 0,
        lod: 0,
        triangles: 0..2,
        material: 0,
    }];
    let metal = |roughness| WorldMaterial {
        albedo: [0.8, 0.15, 0.03],
        pbr: Some(MetallicRoughness {
            metallic: 1.,
            roughness,
        }),
        ..Default::default()
    };
    let mut direct = lighting;
    direct.lights = vec![PointLight {
        position: [0., 0., 2.],
        radius: 6.,
        power: [3.; 3],
    }];
    receiver.submit_scene(direct, vec![receiver_binding])?;
    receiver.set_materials(vec![metal(0.3)], &ranges)?;
    let gloss = draw(one())?;
    let uploads = receiver.statistics();
    assert!(receiver.update_material(0, metal(f32::NAN)).is_err());
    receiver.update_material(0, metal(0.95))?;
    let rough = draw(one())?;
    assert!(gloss != rough && rough != dark);
    let after = receiver.statistics();
    assert_eq!(after.actor_bytes, uploads.actor_bytes);
    assert_eq!(after.material_bytes, uploads.material_bytes + 48);
    assert_eq!(after.light_merges, uploads.light_merges);
    Ok(())
}

#[test]
fn translucent_worlds_share_native_depth_and_weighted_compositing() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let red = fixture("engine/alpha/red", 1)?;
    let blue = fixture("engine/alpha/blue", 1)?;
    let frame = |z, tint| Frame {
        ambient: [1.; 3],
        actors: vec![Actor {
            position: [0., 0., z],
            scale: 0.35,
            tint,
            radius: 1.5,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(red.set_opacity(0.).is_err() && red.set_opacity(f32::NAN).is_err());
    red.set_opacity(0.5)?;
    blue.set_opacity(0.5)?;
    red.set_native_shadows(true)?;
    red.submit(frame(1., [1., 0., 0.]))?;
    blue.submit(frame(1.2, [0., 0., 1.]))?;
    let mut app = SceneExtensionProbe::new();
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SceneExtensionProbe")?;
    let mut draw = |names: Vec<String>, msaa: bool| -> TestResult<[u8; 4]> {
        app.set_msaa(msaa);
        live.set("msaa", Value::Bool(msaa))?;
        app.set_extensions(names.clone());
        live.set("extensions", Value::StringList(names))?;
        let a = renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
        let b = renderer.snapshot(&live.render_shared(), 96, 80, 1., &Interaction::default())?;
        assert!(a.rgba == b.rgba);
        let k = 4 * (40 * 96 + 48);
        Ok(a.rgba[k..k + 4].try_into()?)
    };
    let pair = || vec![red.name().into(), blue.name().into()];
    for msaa in [false, true] {
        let baseline = draw(vec![], msaa)?;
        let mixed = draw(pair(), msaa)?;
        let mut reverse = pair();
        reverse.reverse();
        let other = draw(reverse, msaa)?;
        assert!(mixed.iter().zip(other).all(|(&a, b)| a.abs_diff(b) <= 1));
        assert!(
            mixed[1] < baseline[1] && mixed[0] > mixed[1] && mixed[2] > mixed[1],
            "{mixed:?}, {baseline:?}"
        );
        assert_eq!(red.statistics().native_shadow_casters, 0);
        assert!(blue.statistics().last_error.is_none());
        blue.submit(frame(-1., [0., 0., 1.]))?;
        assert_eq!(draw(vec![blue.name().into()], msaa)?, baseline);
        blue.submit(frame(1.2, [0., 0., 1.]))?;
    }
    red.set_opacity(1.)?;
    let solid = draw(vec![red.name().into()], false)?;
    assert!(solid[0] > 220 && solid[1] < 5 && solid[2] < 5);
    Ok(())
}

#[test]
fn hardware_palette_indices_layered_maps_and_pick_winding() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SceneExtensionProbe")?;
    live.set("actor", Value::Bool(false))?;
    let mut draw = |gpu: &GpuWorld| -> TestResult<Vec<u8>> {
        app.set_extensions(vec![gpu.name().into()]);
        live.set("extensions", Value::StringList(vec![gpu.name().into()]))?;
        let a = renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
        let b = renderer.snapshot(&live.render_shared(), 96, 80, 1., &Interaction::default())?;
        assert!(a.rgba == b.rgba);
        assert!(
            gpu.statistics().last_error.is_none(),
            "{:?}",
            gpu.statistics()
        );
        Ok(a.rgba)
    };
    let source = |name| scene_fixture(name, 1, false, [224, 130, 186, 255]);
    let a = source("engine/indexed")?;
    let b = source("engine/unindexed")?;
    b.set_indexed(false)?;
    let surface = WorldMaterial {
        pbr: Some(MetallicRoughness {
            metallic: 0.4,
            roughness: 0.65,
        }),
        ..Default::default()
    };
    let range = MaterialRange {
        mesh: 0,
        lod: 0,
        triangles: 0..2,
        material: 0,
    };
    for gpu in [&a, &b] {
        gpu.set_materials(vec![surface], std::slice::from_ref(&range))?;
        gpu.submit_scene(
            Frame {
                actors: vec![Actor {
                    radius: 1.5,
                    ..Default::default()
                }],
                ambient: [0.2; 3],
                lights: vec![PointLight {
                    position: [0., 0., 2.],
                    radius: 6.,
                    power: [6.; 3],
                }],
                ..Default::default()
            },
            vec![Instance {
                voxelize: false,
                ..Default::default()
            }],
        )?;
    }
    let base = draw(&a)?;
    assert_eq!(a.statistics().indexed_vertices, 4);
    assert_eq!(a.statistics().index_bytes, 24);
    assert!(base == draw(&b)?);
    a.set_single_sided(true)?;
    let back = a.pick(
        ViewRay3D {
            origin: Point3D::new(0., 0., -5.),
            direction: Vector3D::new(0., 0., 1.),
            ..ray(0.)
        },
        &[],
    )?;
    let front = a.pick(ray(0.), &[])?;
    assert!(base == draw(&a)?);
    assert!(matches!(back.poll(), Poll::Ready(Ok(None))));
    assert!(matches!(front.poll(), Poll::Ready(Ok(Some(_)))));
    let rect = Some([0., 0., 1., 1.]);
    let mut layer = MaterialLayers::default();
    assert!(
        a.set_material_layers(vec![MaterialLayers {
            clearcoat: f32::NAN,
            ..layer
        }])
        .is_err()
    );
    assert!(a.set_material_layers(vec![layer; 2]).is_err());
    assert!(
        a.set_material_layers(vec![MaterialLayers {
            normal: Some([0., 1., 0., 0.]),
            ..layer
        }])
        .is_err()
    );
    let mut prev = base.clone();
    for i in 0..4 {
        match i {
            0 => layer.normal = rect,
            1 => layer.orm = rect,
            2 => layer.environment = rect,
            _ => layer.clearcoat = 0.85,
        }
        a.set_material_layers(vec![layer])?;
        let pixels = draw(&a)?;
        assert!(pixels != prev, "inactive layer {i}");
        prev = pixels;
    }
    assert_eq!(a.statistics().layer_bytes, 4 * 128);
    assert!(a.update_material(0, WorldMaterial::default()).is_err());
    a.set_opacity(0.6)?;
    assert!(draw(&a)? != prev);
    a.set_opacity(1.)?;
    a.set_material_layers(vec![])?;
    assert!(draw(&a)? == base);
    for gpu in [&a, &b] {
        gpu.set_materials(
            vec![
                surface,
                WorldMaterial {
                    emission: [1., 0., 0.],
                    ..surface
                },
            ],
            &[
                MaterialRange {
                    triangles: 0..1,
                    ..range.clone()
                },
                MaterialRange {
                    triangles: 1..2,
                    material: 1,
                    ..range.clone()
                },
            ],
        )?;
    }
    let split = draw(&a)?;
    assert!(split != base && split == draw(&b)?);
    assert_eq!(
        a.statistics().index_bytes,
        0,
        "material seams need distinct vertices"
    );
    Ok(())
}

#[test]
fn device_budget_reserves_shared_scratch_and_releases_all_leases() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    let a = scene_fixture("engine/pool/a", 4, false, [255; 4])?;
    let b = scene_fixture("engine/pool/b", 4, false, [255; 4])?;
    for gpu in [&a, &b] {
        gpu.set_light_group(Some("pool"))?;
        gpu.submit(Frame {
            actors: vec![Actor::default()],
            ambient: [1.; 3],
            ..Default::default()
        })?;
    }
    let draw = |renderer: &mut Renderer, app: &SceneExtensionProbe| {
        renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())
    };
    app.set_extensions(vec![a.name().into(), b.name().into()]);
    let cost = a.reservation();
    let size = cost.buffer_bytes + cost.atlas_bytes;
    renderer.set_world_memory_limit(size)?;
    draw(&mut renderer, &app)?;
    let one = renderer.world_memory_usage();
    assert_eq!(one.reserved_bytes, size);
    assert!(one.rejected > 0);
    assert!(renderer.set_world_memory_limit(size - 1).is_err());
    let scratch = 48 * 9 * 9 * 9;
    let vertices = 6 * 112;
    renderer.set_world_memory_limit(size * 2 - scratch - vertices)?;
    app.set_extension_revision(1);
    draw(&mut renderer, &app)?;
    let both = renderer.world_memory_usage();
    assert_eq!(both.reserved_bytes, size * 2 - scratch - vertices);
    assert_eq!(
        (both.geometry_bytes, both.geometry_saved_bytes),
        (vertices, vertices)
    );
    assert_eq!(both.scratch_bytes, scratch);
    assert_eq!(both.scratch_saved_bytes, scratch);
    assert_eq!(b.statistics().shared_light_frames, 1);
    b.submit(Frame {
        actors: vec![Actor::default()],
        lights: vec![PointLight {
            position: [0., 0., 2.],
            radius: 1.,
            power: [1.; 3],
        }],
        ..Default::default()
    })?;
    draw(&mut renderer, &app)?;
    assert_eq!(b.statistics().shared_light_frames, 1);
    a.release_gpu();
    assert_eq!(renderer.world_memory_usage().reserved_bytes, size);
    b.release_gpu();
    assert_eq!(renderer.world_memory_usage().reserved_bytes, 0);
    assert_eq!(renderer.world_memory_usage().scratch_bytes, 0);
    assert_eq!(renderer.world_memory_usage().geometry_bytes, 0);
    assert_eq!(renderer.world_memory_usage().geometry_saved_bytes, 0);
    Ok(())
}

#[test]
fn adaptive_detail_ignores_delayed_samples_and_recovers_slowly() -> TestResult {
    use xrack::engine::LodBudget;
    assert!(LodBudget::new(Duration::ZERO, 0.5).is_err());
    let mut budget = LodBudget::new(Duration::from_millis(12), 0.6)?;
    for i in 1..=2 {
        assert!(budget.observe(i, DT).is_none());
        assert!(budget.observe(i, DT).is_none());
    }
    assert!(budget.observe(0, DT).is_none());
    assert_eq!(budget.observe(3, DT), Some(0.8));
    for i in 4..=15 {
        budget.observe(i, DT);
    }
    assert_eq!(budget.scale(), 0.6);
    for i in 16..105 {
        assert!(budget.observe(i, Duration::from_millis(5)).is_none());
    }
    assert!(budget.observe(105, Duration::from_millis(5)).is_some());
    assert!(budget.scale() > 0.6);
    Ok(())
}

#[test]
fn city_layers_share_one_camera_and_three_shadow_cascades() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut city = city_load::City::new("regression/city")?;
    let mut app = city_ui::CityProbe::new();
    let preview = xrack_compiler::prepare_preview(
        include_str!("city/viewport.xr"),
        "city/viewport.xr",
        Default::default(),
    )?;
    let live = xrack_interpreter::Program::from_module(&preview.module)?.create("CityProbe")?;
    app.set_extensions(city.names());
    app.set_atlas(512);
    live.set("extensions", Value::StringList(city.names()))?;
    live.set("atlas", Value::Int(512))?;
    let mut previous = None;
    for time in [0., 0.3, 1.7] {
        let (x, pan) = city.update(time)?;
        app.set_track(x);
        app.set_pan(pan);
        live.set("track", Value::Float(x))?;
        live.set("pan", Value::Float(pan))?;
        let before = renderer.scene_shadow_passes();
        let a = renderer.snapshot(&app.render_shared(), 960, 540, 1., &Interaction::default())?;
        assert_eq!(renderer.scene_shadow_passes() - before, 3);
        let b = renderer.snapshot(&live.render_shared(), 960, 540, 1., &Interaction::default())?;
        assert!(a.rgba == b.rgba, "backend mismatch at {time}");
        assert!(previous.as_ref() != Some(&a.rgba));
        previous = Some(a.rgba);
    }
    let mut count = 0;
    for group in &city.groups {
        let s = group.gpu.statistics();
        assert!(
            s.last_error.is_none() && s.light_grid_updates >= 3,
            "{} {s:?}",
            group.name
        );
        assert_eq!(s.actor_uploads, 1);
        assert_eq!(s.native_shadow_casters as usize, group.frame.actors.len());
        assert_eq!(s.visible_per_range.iter().sum::<u32>(), s.visible);
        assert!(s.color_triangles > 0);
        if group.name == "pedestrians" {
            assert!(group.triangles[0] >= 45_000 && s.sampled_poses == 12);
        }
        if group.name == "towers" {
            assert!(s.rigid);
        }
        count += group.frame.actors.len();
    }
    assert_eq!(count, 100_000);
    let old = previous.ok_or("missing color")?;
    for group in &city.groups {
        group.gpu.set_light_grid(false)?;
    }
    let reference =
        renderer.snapshot(&app.render_shared(), 960, 540, 1., &Interaction::default())?;
    assert!(reference.rgba == old);
    for g in &city.groups {
        g.gpu.release_gpu();
        g.gpu.set_light_grid(true)?;
        if !matches!(g.name, "pedestrians" | "crowd") {
            g.gpu.set_probe_shadows(true)?;
        }
        assert!(g.gpu.set_shadow_lod(3).is_err());
        g.gpu.set_shadow_lod((g.triangles.len() - 1) as u8)?;
    }
    let cached = renderer.snapshot(&app.render_shared(), 960, 540, 1., &Interaction::default())?;
    assert!(
        cached.rgba
            == renderer
                .snapshot(&live.render_shared(), 960, 540, 1., &Interaction::default())?
                .rgba
    );
    assert!(cached.rgba != old);
    assert!(
        city.groups
            .iter()
            .filter(|g| g.gpu.statistics().rigid)
            .all(|g| g.gpu.statistics().shadow_grid_updates > 0)
    );
    app.set_cast(false);
    let unlit = renderer.snapshot(&app.render_shared(), 960, 540, 1., &Interaction::default())?;
    assert!(unlit.rgba != cached.rgba);
    Ok(())
}

#[test]
fn moving_lights_preserve_the_last_valid_set_and_all_mask_words() -> TestResult {
    let gpu = fixture("engine/lamp-grid", 2)?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    app.set_extensions(vec![gpu.name().into()]);
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    gpu.submit_scene(
        Frame {
            actors: vec![Actor::default()],
            ..Default::default()
        },
        vec![Instance {
            voxelize: false,
            ..Default::default()
        }],
    )?;
    let mut draw = || renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default());
    let dark = draw()?;
    for count in [1, 8, 9, 31, 32, 33, 63, 64, 65, 96, 97, 128] {
        let mut lights = vec![
            PointLight {
                position: [-5., 2., 3.],
                power: [2.; 3],
                radius: 0.25
            };
            count
        ];
        lights[count - 1] = PointLight {
            position: [0.5, -0.25, 1.5],
            power: [1., 0.4, 0.],
            radius: 2.,
        };
        gpu.set_lights(&lights)?;
        gpu.set_light_grid(true)?;
        let a = draw()?;
        assert!(a.rgba != dark.rgba);
        gpu.set_light_grid(false)?;
        assert!(a.rgba == draw()?.rgba, "wrong mask for {count} lights");
        lights[0].radius = f32::NAN;
        assert!(gpu.set_lights(&lights).is_err());
        assert!(a.rgba == draw()?.rgba);
    }
    gpu.set_lights(&[])?;
    assert!(dark.rgba == draw()?.rgba);
    Ok(())
}

#[test]
fn offscreen_ring_applies_backpressure_and_preserves_submission_order() -> TestResult {
    use xrack::renderer::OffscreenQueue;
    let mut r = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let app = SceneExtensionProbe::new();
    let scene = app.render_shared();
    let input = Interaction::default();
    for (size, depth) in [([0, 80], 1), ([96, 80], 0), ([96, 80], 4)] {
        assert!(OffscreenQueue::<usize>::new(&r, size, depth).is_err());
    }
    for depth in 1..=3 {
        let mut q = OffscreenQueue::new(&r, [96, 80], depth)?;
        let wait = Duration::from_secs(10);
        assert!(q.retire(wait, |_, _| ()).is_ok_and(|tag| tag.is_none()));
        for i in 0..depth {
            q.submit(&mut r, &scene, 1., &input, i)?;
        }
        assert!(q.is_full());
        assert!(q.submit(&mut r, &scene, 1., &input, 999).is_err());
        for i in 0..depth * 2 {
            let id = q.retire(wait, |tag, frame| {
                assert_eq!(
                    [frame.texture().width(), frame.texture().height()],
                    [96, 80]
                );
                tag
            })?;
            assert_eq!(id, Some(i));
            if i < depth {
                q.submit(&mut r, &scene, 1., &input, i + depth)?;
            }
        }
        assert!(q.is_empty());
    }
    Ok(())
}

#[test]
fn late_input_tracks_headroom_and_recovers_after_stalls() {
    use std::time::Instant;
    use xrack::renderer::OffscreenPacer;

    let mut pacer = OffscreenPacer::default();
    let mut last = Instant::now();
    // Sixteen milliseconds of service minus two for recording and 1.5 ms
    // of scheduling margin. A single slow retirement must not add latency.
    for i in 0..32 {
        let sample = pacer.input_deadline().unwrap_or(last);
        let submit = sample + Duration::from_millis(2);
        last += Duration::from_millis(if i == 30 { 40 } else { 16 });
        pacer.observe(sample, submit, last);
        if i < 8 {
            assert_eq!(pacer.input_deadline(), None);
        }
    }
    assert_eq!(
        pacer.input_deadline(),
        Some(last + Duration::from_micros(12500))
    );
    let sample = pacer.input_deadline().unwrap();
    let submitted = sample + Duration::from_millis(4);
    // The previous frame already finished. Start the next update earlier.
    pacer.observe(sample, submitted, submitted);
    assert_eq!(
        pacer.input_deadline(),
        Some(submitted + Duration::from_micros(10500))
    );
    let resume = submitted + Duration::from_secs(1);
    pacer.observe(resume, resume, resume);
    assert_eq!(pacer.input_deadline(), None);
    for i in 1..=20 {
        let end = resume + Duration::from_millis(10 * i);
        pacer.observe(end - Duration::from_millis(10), end, end);
        assert_eq!(pacer.input_deadline(), None);
    }
    // A discontinuous sequence of observations must also reset history.
    pacer.observe(resume, resume, resume);
    assert_eq!(pacer.input_deadline(), None);
}

#[test]
fn managed_assets_join_the_authored_view_and_release_without_extension_wiring() -> TestResult {
    use xrack::engine::{Particle, ParticleSystem, RenderAsset, SceneLighting, VirtualTexture};
    use xrack::scene3d::Mesh3D;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut rt = GameRuntime::new(GameApp::new(DT)?);
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let reads = calls.clone();
    let asset = RenderAsset::mesh(Mesh3D::Box)?
        .capacity(1)
        .occluder(true)
        .texture(
            VirtualTexture {
                edge: 2,
                side: 2,
                slots: 4,
                uploads_per_frame: 2,
                root: [255; 4].repeat(4),
            },
            move |_| {
                reads.set(reads.get() + 1);
                Ok(Some([255, 255, 255, 255].repeat(4)))
            },
        )
        .particles(ParticleSystem {
            particles: vec![Particle {
                position: [0., 0., 0.],
                velocity: [0.; 3],
                radius: 0.02,
                lifetime: 2.,
                color: [1., 0., 0.],
            }],
            gravity: [0.; 3],
            drag: 0.,
            restitution: 0.,
        });
    rt.render.add_asset(7, asset)?;
    rt.render.set_lighting(
        7,
        SceneLighting {
            ambient: [0.8; 3],
            indirect_gain: 0.2,
            ..Default::default()
        },
    )?;
    assert!(rt.render.add_mesh(7, Mesh3D::Box).is_err());
    assert_eq!(rt.render.batches().count(), 0);
    let app = SceneExtensionProbe::new();
    let preview = xrack_compiler::prepare_preview(
        include_str!("custom_render.xr"),
        "custom_render.xr",
        Default::default(),
    )?;
    let live =
        xrack_interpreter::Program::from_module(&preview.module)?.create("SceneExtensionProbe")?;
    let snap = |renderer: &mut Renderer, node: &xrack::runtime::Node| {
        renderer
            .snapshot(node, 96, 80, 1., &Interaction::default())
            .map(|s| s.rgba)
    };
    let initial = snap(&mut renderer, &app.render_shared())?;
    let spawn = |rt: &mut GameRuntime, x: f64| {
        rt.app.world.spawn((
            Model {
                prefab: 7,
                transform: Transform3D::from_trs(
                    Point3D::new(x, 0., 1.2),
                    xrack::Quaternion3D::IDENTITY,
                    Vector3D::new(0.55, 0.55, 0.55),
                ),
            },
            RenderStyle {
                tint: [1., 0., 0.],
                ..Default::default()
            },
        ))
    };
    let a = spawn(&mut rt, -1.);
    let b = spawn(&mut rt, 1.);
    let (first, sample) = rt.render_frame(DT, &mut renderer, &app, None, snap)?;
    assert_eq!((sample.render.visible, sample.render.allocated), (2, 2));
    assert!(initial != first);
    assert!(
        rt.render
            .statistics()
            .iter()
            .all(|(_, _, s)| s.draws > 0 && s.last_error.is_none())
    );
    // live_particles and page demand are asynchronous readbacks.
    let mut stable = None;
    for _ in 0..6 {
        let (pixels, sample) =
            rt.render_frame(Duration::ZERO, &mut renderer, &app, Some("view"), snap)?;
        assert_eq!(sample.render.inspected, 0);
        stable = Some(pixels);
    }
    assert_eq!(
        rt.render
            .statistics()
            .iter()
            .filter(|(_, _, s)| s.live_particles > 0)
            .count(),
        1
    );
    let (live_pixels, _) = rt.render_frame(Duration::ZERO, &mut renderer, &live, None, snap)?;
    assert!(Some(live_pixels) == stable);
    assert!(
        rt.render
            .statistics()
            .iter()
            .any(|(_, _, s)| s.depth_builds > 0 && s.actor_bytes == 80)
    );
    assert!(calls.get() > 0, "no virtual texture requests");
    assert!(
        initial == snap(&mut renderer, &app.render_shared())?,
        "host mutated the authored scene"
    );
    let before: u64 = rt
        .render
        .statistics()
        .iter()
        .map(|(_, _, s)| s.actor_bytes)
        .sum();
    rt.app.world.get_mut::<RenderStyle>(a).unwrap().tint = [0., 1., 0.];
    let (changed, patch) = rt.render_frame(DT, &mut renderer, &app, None, snap)?;
    assert_eq!((patch.render.inspected, patch.render.updated), (1, 1));
    assert!(Some(changed) != stable);
    assert_eq!(
        rt.render
            .statistics()
            .iter()
            .map(|(_, _, s)| s.actor_bytes)
            .sum::<u64>()
            - before,
        80
    );
    rt.app.world.despawn(b);
    rt.app.world.despawn(a);
    let (empty, sample) = rt.render_frame(DT, &mut renderer, &app, None, snap)?;
    assert_eq!(sample.render.released, 2);
    assert_eq!(rt.render.batches().count(), 0);
    assert!(empty == initial);
    rt.shutdown()?;
    Ok(())
}

#[test]
fn managed_clip_runs_on_the_gpu_without_republishing_the_actor() -> TestResult {
    use xrack::{
        engine::{Clip, RenderAsset},
        scene3d::MeshAsset,
    };
    let file = xrack_scene_import::load_mesh_file(
        std::env::var_os("XRACK_SKIN").ok_or("missing skin")?,
        Default::default(),
    )?;
    let Some(MeshAsset::Animated(model)) = file.asset.asset() else {
        return Err("expected an animated model".into());
    };
    let node = model
        .nodes()
        .iter()
        .position(|n| n.skin.is_some())
        .ok_or("missing skin")?;
    let mut rt = GameRuntime::new(GameApp::new(DT)?);
    let asset = RenderAsset::animated(model, node, 0, 2.)?;
    rt.render.add_asset(5, asset)?;
    rt.app.world.spawn((
        Model {
            prefab: 5,
            transform: Transform3D::IDENTITY,
        },
        RenderStyle {
            clip: Clip {
                fps: model.clips()[0].duration() / (2. * DT.as_secs_f32()),
                ..Default::default()
            },
            ..Default::default()
        },
    ));
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    let mut frame = || {
        rt.render_frame(DT, &mut renderer, &app, None, |renderer, root| {
            renderer
                .snapshot(root, 96, 80, 1., &Interaction::default())
                .map(|s| s.rgba)
        })
    };
    let (rest, first) = frame()?;
    let (bent, second) = frame()?;
    let (cycled, third) = frame()?;
    assert!(rest != bent && rest == cycled);
    assert_eq!(
        (
            first.render.allocated,
            second.render.updated,
            third.render.updated
        ),
        (1, 0, 0)
    );
    assert_eq!(rt.render.statistics()[0].2.actor_uploads, 1);
    Ok(())
}

#[test]
fn prepared_world_checks_identity_settings_and_overflow_before_commit() -> TestResult {
    let mut render = xrack::engine::RenderWorld::default();
    register(&mut render, "engine/prepare", 2)?;
    let mut first = GameApp::new(DT)?;
    let old = first.world.spawn((model(),));
    let limits = MemoryLimits::default();
    render.extract(&first.world, first.time(), 0., limits)?;
    let schema = render.schema();
    let (mut second, staged, ids) = std::thread::spawn(move || -> Result<_, String> {
        let mut app = GameApp::new(DT).map_err(|e| e.to_string())?;
        let ids = (0..5)
            .map(|_| app.world.spawn((model(),)))
            .collect::<Vec<_>>();
        let staged = schema.prepare(&app.world, app.time(), 0.)?;
        Ok((app, staged, ids))
    })
    .join()
    .unwrap()?;
    assert!(!first.world.revision().same_world(second.world.revision()));
    assert!(render.publish(&first.world, staged, limits).is_err());
    let prepare = |r: &xrack::engine::RenderWorld, app: &GameApp| {
        r.schema().prepare(&app.world, app.time(), 0.)
    };
    let stale = prepare(&render, &second)?;
    second.world.insert(ids[0], RenderStyle::default()).unwrap();
    assert!(render.publish(&second.world, stale, limits).is_err());
    let stale = prepare(&render, &second)?;
    render.set_layer_mask(Some(1));
    assert!(render.publish(&second.world, stale, limits).is_err());
    let denied = prepare(&render, &second)?;
    assert!(
        render
            .publish(
                &second.world,
                denied,
                MemoryLimits {
                    gpu_bytes: 0,
                    ..limits
                }
            )
            .is_err()
    );
    assert!(render.slot(old).is_some());
    assert_eq!(render.references(7), 1);
    assert_eq!(render.batches().count(), 1);
    let staged = prepare(&render, &second)?;
    let done = render.publish(&second.world, staged, limits)?;
    assert_eq!((done.inserted, done.removed, done.allocated), (5, 1, 2));
    assert!(render.slot(old).is_none());
    for (i, id) in ids.iter().enumerate() {
        let slot = render.slot(*id).unwrap();
        assert_eq!((slot.batch, slot.row), (i / 2, i % 2));
    }
    assert_eq!(
        render
            .extract(&second.world, second.time(), 0., limits)?
            .inspected,
        0
    );
    Ok(())
}

#[test]
fn gpu_origin_translation_matches_fresh_draw_shadow_and_pick_without_actor_upload() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let batch = fixture("grid/translated", 4)?;
    let reference = fixture("grid/direct", 4)?;
    let mut app = SceneExtensionProbe::new();
    app.set_world_shadows(true);
    let actor = |x| Actor {
        position: [x, 0., 1.25],
        scale: 0.23,
        radius: 1.6,
        ..Default::default()
    };
    let draw = |renderer: &mut Renderer, app: &SceneExtensionProbe| {
        renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())
    };
    for (gpu, x) in [(&batch, 128.75), (&reference, 0.75)] {
        gpu.set_native_shadows(true)?;
        gpu.submit(Frame {
            actors: vec![actor(x)],
            ambient: [1.; 3],
            ..Default::default()
        })?;
    }
    app.set_extensions(vec![batch.name().into()]);
    let old = draw(&mut renderer, &app)?;
    let bytes = batch.statistics().actor_bytes;
    batch.shift_origin([-128., 0., 0.])?;
    let pick = batch.pick(ray(0.75), &[])?;
    let shifted = draw(&mut renderer, &app)?;
    assert_ne!(old.rgba, shifted.rgba);
    assert_eq!(batch.statistics().actor_bytes, bytes);
    assert!(matches!(pick.poll(), Poll::Ready(Ok(Some(_)))));
    app.set_extensions(vec![reference.name().into()]);
    assert_eq!(draw(&mut renderer, &app)?.rgba, shifted.rgba);
    app.set_extensions(vec![batch.name().into()]);
    batch.replace_tail(1, &[(actor(-0.75), Instance::default())])?;
    let left = batch.pick(ray(-0.75), &[])?;
    let both = draw(&mut renderer, &app)?;
    assert!(matches!(left.poll(), Poll::Ready(Ok(Some(_)))));
    assert_ne!(both.rgba, shifted.rgba);
    assert_eq!(batch.statistics().actor_bytes, bytes + 80);
    let invalid = Actor {
        radius: -1.,
        ..actor(1.)
    };
    assert!(
        batch
            .replace_tail(0, &[(invalid, Instance::default())])
            .is_err()
    );
    assert_eq!(batch.actor_count(), 2);
    assert!(batch.replace_tail(3, &[]).is_err());
    batch.replace_tail(1, &[])?;
    assert_eq!(draw(&mut renderer, &app)?.rgba, shifted.rgba);
    assert_eq!(batch.statistics().actor_bytes, bytes + 80);
    Ok(())
}

#[test]
fn fragmented_gpu_writes_match_full_submission_and_deduplicate_slots() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let a = fixture("engine/scattered", 260)?;
    let b = fixture("engine/direct", 260)?;
    let mut app = SceneExtensionProbe::new();
    let draw = |renderer: &mut Renderer, app: &SceneExtensionProbe| {
        renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())
    };
    let mut frame = Frame {
        actors: vec![
            Actor {
                position: [100., 0., 1.25],
                scale: 0.23,
                radius: 1.6,
                ..Default::default()
            };
            260
        ],
        ambient: [1.; 3],
        ..Default::default()
    };
    a.submit(frame.clone())?;
    app.set_extensions(vec![a.name().into()]);
    let empty = draw(&mut renderer, &app)?;
    let before = a.statistics();
    for i in (0..260).step_by(2).rev() {
        frame.actors[i].position[0] = 125. + i as f32;
        a.update_actor(i, frame.actors[i], Instance::default())?;
    }
    frame.actors[40].position[0] = 0.75;
    a.update_actor(40, frame.actors[40], Instance::default())?;
    let ticket = a.pick(ray(0.75), &[])?;
    let sparse = draw(&mut renderer, &app)?;
    assert_ne!(sparse.rgba, empty.rgba);
    assert!(matches!(ticket.poll(), Poll::Ready(Ok(Some(_)))));
    let after = a.statistics();
    assert_eq!(after.actor_uploads - before.actor_uploads, 1);
    assert_eq!(after.actor_bytes - before.actor_bytes, 130 * 80);
    assert_eq!(after.actor_index_bytes - before.actor_index_bytes, 130 * 4);
    b.submit(frame)?;
    app.set_extensions(vec![b.name().into()]);
    assert_eq!(draw(&mut renderer, &app)?.rgba, sparse.rgba);
    Ok(())
}
