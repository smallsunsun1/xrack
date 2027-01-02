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

use projection_fixtures::{fixture, model, register, scene_fixture};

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
#[test]
fn ecs_to_gpu_sparse_frames_unified_hit_order_and_resource_release() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut runtime = GameRuntime::new(GameApp::new(DT)?);
    register(&mut runtime.render, "engine/sparse", 2)?;
    use xrack::assets::{AssetDatabase, AssetEvent, AssetServer, GpuOutcome};
    let mut db = AssetDatabase::default();
    db.register("sparse", "sparse".into(), Default::default())?;
    let mut assets = AssetServer::new(db, 32, 1);
    let key = assets.key("sparse").unwrap();
    let mesh = assets.load_graph(&key, |_, _| Ok(((), 1)))?;
    let lease = assets.gpu_lease(mesh.handle()).unwrap();
    let residency = lease.residency();
    runtime.render.keep_resident(7, lease)?;
    let mut events = assets.subscribe();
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
        include_str!("../rendering/custom/custom_render.xr"),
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
    let Some(xrack::PropertyRef::SceneObjects(native)) = view.properties.get("model") else {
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
    let frame_csv = String::from_utf8_lossy(&frames);
    let header = frame_csv.lines().next().unwrap();
    assert!(header.ends_with("resident_gpu_row_bytes"));
    assert!(
        frame_csv
            .lines()
            .skip(1)
            .all(|line| line.split(',').count() == header.split(',').count())
    );
    let csv = String::from_utf8_lossy(&systems);
    assert!(
        csv.lines()
            .next()
            .is_some_and(|header| header.ends_with(",row_batches"))
    );
    assert!(
        csv.lines()
            .any(|row| row.contains("inspect") && row.ends_with(",0"))
    );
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
    assert!(contents.lines().all(|s| s.split(',').count() == 52));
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
    runtime.shutdown_with_renderer(&mut renderer)?;
    runtime.shutdown_with_renderer(&mut renderer)?;
    assert_eq!(renderer.scene_draw_stats().resident_table_slots, 0);
    assert!(matches!(events.next(),Some(AssetEvent::GpuReleased(h)) if h.key()=="sparse"));
    renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    assert_eq!(assets.poll_gpu(), 1);
    assert!(
        matches!(events.next(),Some(AssetEvent::GpuRetired{residency:id,outcome:GpuOutcome::Completed,..}) if id==residency)
    );
    assert!(events.next().is_none());
    assert!(runtime.advance(DT).is_err());
    Ok(())
}

#[test]
fn resident_suffix_edits_preserve_order_and_reject_the_entire_invalid_patch() -> TestResult {
    let mut app = GameApp::new(DT)?;
    let mut render = xrack::engine::RenderWorld::default();
    register(&mut render, "engine/resident-suffix", 8)?;
    let first = app.world.spawn((model(), RenderStyle::default()));
    let middle = app.world.spawn((model(),));
    let tail = app.world.spawn((model(),));
    let limits = MemoryLimits::default();
    let initial = render.extract(&app.world, app.time(), 1., limits)?;
    assert_eq!((initial.visible, initial.batches), (3, 1));
    let stable = render.slot(first);
    let last = render.slot(tail);
    let memory = render.reservation();
    let prior = *render.projected_actor(first).unwrap();
    app.world.get_mut::<RenderStyle>(first).unwrap().tint = [0.25, 0.5, 0.75];
    app.world.despawn(tail);
    let replacement = app.world.spawn((model(), RenderStyle::default()));
    let small = MemoryLimits {
        gpu_bytes: 0,
        ..limits
    };
    assert!(render.extract(&app.world, app.time(), 1., small).is_err());
    assert_eq!(render.slot(tail), last);
    assert_eq!(render.slot(replacement), None);
    assert_eq!(render.projected_actor(first), Some(&prior));
    app.world
        .get_mut::<RenderStyle>(replacement)
        .unwrap()
        .binding
        .mesh = u32::MAX;
    assert!(render.extract(&app.world, app.time(), 1., limits).is_err());
    assert_eq!(render.projected_actor(first), Some(&prior));
    assert_eq!(render.slot(tail), last);
    app.world
        .get_mut::<RenderStyle>(replacement)
        .unwrap()
        .binding
        .mesh = 0;
    let mixed = render.extract(&app.world, app.time(), 1., limits)?;
    assert!(!mixed.reconciled);
    assert_eq!(
        (
            mixed.inspected,
            mixed.updated,
            mixed.inserted,
            mixed.removed
        ),
        (3, 1, 1, 1)
    );
    assert_eq!(render.slot(tail), None);
    assert_eq!(render.slot(first), stable);
    assert_eq!(render.slot(replacement), last);
    assert_eq!(render.reservation(), memory);
    let extra = app.world.spawn((model(),));
    let appended = render.extract(&app.world, app.time(), 1., limits)?;
    assert!(!appended.reconciled);
    assert_eq!(
        (appended.inspected, appended.inserted, appended.visible),
        (1, 1, 4)
    );
    assert_eq!(render.batches().next().unwrap().2.actor_count(), 4);
    app.world.despawn(extra);
    let shortened = render.extract(&app.world, app.time(), 1., limits)?;
    assert!(!shortened.reconciled);
    assert_eq!(
        (shortened.inspected, shortened.removed, shortened.visible),
        (1, 1, 3)
    );
    assert_eq!(render.batches().next().unwrap().2.actor_count(), 3);
    app.world.despawn(middle);
    let reordered = render.extract(&app.world, app.time(), 1., limits)?;
    assert!(reordered.reconciled);
    assert_eq!(render.slot(replacement).unwrap().row, 1);
    assert_eq!(render.slot(first), stable);
    Ok(())
}

#[test]
fn render_projection_handles_one_hundred_thousand_entities_and_sparse_mutation() -> TestResult {
    projection_fixtures::dense_projection()?;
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
    assert!(matches!(
        runtime.step(),
        Err(xrack::game::GameError::Presentation(_))
    ));
    assert_eq!(runtime.app.time().tick, sample.time.tick + 1);
    assert!(!runtime.app.failed());
    assert_eq!(
        runtime.app.world.resource::<xrack::game::FixedTime>(),
        Some(&runtime.app.time())
    );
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
fn rejected_presentation_keeps_serial_and_parallel_worlds_committed() -> TestResult {
    use std::num::NonZeroUsize;
    use xrack::{
        ecs::ComputeBudget,
        game::{GameError, GameSession, WorldSet},
    };
    let budget = ComputeBudget::new(NonZeroUsize::new(2).unwrap());
    for parallel in [false, true] {
        let mut runtime = GameRuntime::new(GameApp::new(DT)?);
        register(&mut runtime.render, "engine/world-admission", 1)?;
        let first = runtime.app.world.spawn((model(),));
        let sample = runtime.step()?;
        runtime.set_limits(MemoryLimits {
            gpu_bytes: sample.memory.atlas_bytes + sample.memory.buffer_bytes,
            ..Default::default()
        })?;
        let second = runtime.app.world.spawn((model(),));
        let mut worlds = WorldSet::new();
        let limited = worlds.mount(runtime)?;
        let other = worlds.mount(GameRuntime::new(GameApp::new(DT)?))?;
        let owner = worlds.token(limited)?;
        let report = if parallel {
            worlds.advance_parallel(DT * 2, &budget)
        } else {
            worlds.advance(DT * 2)
        };
        assert_eq!(report[&limited].steps, 1);
        assert!(matches!(
            report[&limited].error,
            Some(GameError::Presentation(_))
        ));
        assert_eq!(report[&other].steps, 2);
        let runtime = worlds.get(limited).unwrap();
        assert!(runtime.is_paused() && !runtime.app.failed());
        assert_eq!(runtime.clock(), sample.time.next_tick()?);
        assert!(runtime.render.slot(first).is_some());
        assert!(runtime.render.slot(second).is_none());
        assert!(owner.is_alive());
        worlds.world_mut(limited).unwrap().remove::<Model>(second);
        worlds.pause(limited, false)?;
        assert_eq!(worlds.step(limited)?.steps, 1);
        assert_eq!(worlds.get(limited).unwrap().clock().tick, 3);
    }
    Ok(())
}

#[test]
fn mutable_stage_failure_retires_the_world_before_extraction() -> TestResult {
    use xrack::{
        assets::AssetUsage,
        engine::StreamMetrics,
        game::{FixedTime, GameError},
    };
    struct FailingStage;
    impl WorldStage for FailingStage {
        fn prepare(&mut self, _: &mut World, _: FixedTime, _: u64) -> Result<(), GameError> {
            Ok(())
        }
        fn usage(&self) -> AssetUsage {
            ().usage()
        }
        fn trim(&mut self) {}
        fn streaming(&self) -> StreamMetrics {
            StreamMetrics::default()
        }
        fn complete(&mut self, world: &mut World) -> Result<usize, GameError> {
            world.spawn((model(),));
            Err(GameError::Host("stream completion failed".into()))
        }
        fn drain(&mut self, _: &mut World) -> Result<(), GameError> {
            Ok(())
        }
    }
    let mut runtime = GameRuntime::with_stage(GameApp::new(DT)?, FailingStage);
    assert!(matches!(runtime.step(), Err(GameError::Host(_))));
    assert!(runtime.app.failed());
    assert_eq!(runtime.app.time().tick, 0);
    assert_eq!(
        runtime.app.world.resource::<FixedTime>(),
        Some(&runtime.app.time())
    );
    assert!(runtime.advance(Duration::ZERO).is_err());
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
        include_str!("../rendering/custom/custom_render.xr"),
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
        include_str!("../rendering/custom/custom_render.xr"),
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
        include_str!("../rendering/custom/custom_render.xr"),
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
        include_str!("../support/city/viewport.xr"),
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
        g.gpu.set_surface_response(SurfaceResponse {
            light_radius: 0.2,
            ..Default::default()
        })?;
    }
    let disk_reference =
        renderer.snapshot(&app.render_shared(), 960, 540, 1., &Interaction::default())?;
    assert!(disk_reference.rgba != old);
    for g in &city.groups {
        g.gpu.set_light_grid(true)?;
    }
    let accelerated =
        renderer.snapshot(&live.render_shared(), 960, 540, 1., &Interaction::default())?;
    assert!(
        accelerated.rgba == disk_reference.rgba,
        "grid or disk visibility changed pixels"
    );
    for g in &city.groups {
        g.gpu.set_surface_response(Default::default())?;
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
    for g in &city.groups {
        if !g.gpu.statistics().rigid {
            continue;
        }
        let filtered = SurfaceResponse {
            light_radius: 0.25,
            ..Default::default()
        };
        assert!(g.gpu.set_surface_response(filtered).is_err());
        g.gpu.release_gpu();
        g.gpu.set_surface_response(filtered)?;
    }
    let filtered =
        renderer.snapshot(&app.render_shared(), 960, 540, 1., &Interaction::default())?;
    assert!(
        filtered.rgba
            == renderer
                .snapshot(&live.render_shared(), 960, 540, 1., &Interaction::default())?
                .rgba
    );
    assert!(
        city.groups
            .iter()
            .all(|g| g.gpu.statistics().last_error.is_none())
    );
    let member = &city
        .groups
        .iter()
        .find(|g| g.gpu.statistics().rigid)
        .ok_or("No rigid batch")?
        .gpu;
    let initial = member.statistics();
    let mut lamps = city_load::lights(1.7);
    lamps[0].power[0] *= 0.5;
    member.set_lights(&lamps)?;
    renderer.snapshot(&app.render_shared(), 960, 540, 1., &Interaction::default())?;
    let dim = member.statistics();
    assert!(dim.probe_updates > initial.probe_updates);
    assert_eq!(dim.shadow_grid_updates, initial.shadow_grid_updates);
    assert_eq!(dim.light_grid_updates, initial.light_grid_updates);
    lamps[0].position[0] += 1.;
    member.set_lights(&lamps)?;
    renderer.snapshot(&app.render_shared(), 960, 540, 1., &Interaction::default())?;
    let moved = member.statistics();
    assert_eq!(moved.shadow_grid_updates, dim.shadow_grid_updates + 1);
    assert_eq!(moved.light_grid_updates, dim.light_grid_updates + 1);
    member.set_surface_response(SurfaceResponse {
        light_radius: 0.125,
        ..Default::default()
    })?;
    renderer.snapshot(&app.render_shared(), 960, 540, 1., &Interaction::default())?;
    assert_eq!(
        member.statistics().shadow_grid_updates,
        moved.shadow_grid_updates + 1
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
fn input_clock_accounts_for_repeated_jitter_and_restores_the_margin() {
    use std::time::Instant;
    use xrack::renderer::OffscreenPacer;
    let mut pacer = OffscreenPacer::default();
    let mut now = Instant::now();
    for n in 0..24 {
        let sample = pacer.input_deadline().unwrap_or(now);
        now += Duration::from_millis(if n % 2 == 0 { 14 } else { 18 });
        pacer.observe(sample, sample + Duration::from_millis(2), now);
    }
    // 14 ms of service, minus a 2 ms preparation and 4 ms of spread.
    assert_eq!(pacer.input_deadline(), Some(now + Duration::from_millis(8)));
    for _ in 0..16 {
        let sample = pacer.input_deadline().unwrap_or(now);
        now += Duration::from_millis(14);
        pacer.observe(sample, sample + Duration::from_millis(2), now);
    }
    assert_eq!(
        pacer.input_deadline(),
        Some(now + Duration::from_micros(10500))
    );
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
        include_str!("../rendering/custom/custom_render.xr"),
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
    let original = frame.actors[0];
    let mut visible = original;
    visible.position[0] = 0.75;
    for invalid_slot in [0, 260] {
        assert!(
            a.update_actors(&[
                (0, visible, Instance::default()),
                (invalid_slot, original, Instance::default())
            ])
            .is_err()
        );
        assert_eq!(a.update_actors(&[(0, original, Instance::default())])?, 0);
    }
    let edits = (0..260)
        .step_by(2)
        .map(|i| {
            frame.actors[i].position[0] = 125. + i as f32;
            (i, frame.actors[i], Instance::default())
        })
        .collect::<Vec<_>>();
    assert_eq!(a.update_actors(&edits)?, 130);
    assert_eq!(a.update_actors(&edits)?, 0);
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

fn subdivided_quad(side: u32, z: f32) -> Vec<Vertex> {
    let mut out = Vec::new();
    for y in 0..side {
        for x in 0..side {
            for [s, t] in [[0, 0], [1, 0], [1, 1], [0, 0], [1, 1], [0, 1]] {
                let u = (x + s) as f32 / side as f32;
                let v = (y + t) as f32 / side as f32;
                out.push(Vertex {
                    position: [2. * u - 1., 2. * v - 1., z],
                    normal: [0., 0., 1.],
                    uv: [u, v],
                    bones: [0; 8],
                    weights: [1., 0., 0., 0., 0., 0., 0., 0.],
                });
            }
        }
    }
    out
}

fn paging_fixture(
    name: &str,
    load: impl Fn(GeometryRequest) -> Result<Vec<Vertex>, String> + Send + Sync + 'static,
) -> TestResult<GpuWorld> {
    let gpu = quad_world(name, subdivided_quad(1, 0.))?;
    gpu.set_geometry_stream(GeometryStream::new(
        GeometryBudget {
            pages: 2,
            uploads_per_frame: 1,
        },
        vec![
            vec![GeometryDetail {
                vertices: 384,
                below_pixels: 0.05
            }];
            2
        ],
        load,
    )?)?;
    gpu.set_native_shadows(true)?;
    Ok(gpu)
}

#[test]
fn streamed_lod_commit_evict_and_failure_keep_a_pickable_root() -> TestResult {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut ui = SceneExtensionProbe::new();
    ui.set_world_shadows(true);
    let fail = Arc::new(AtomicBool::new(false));
    let source = fail.clone();
    let gpu = paging_fixture("world/paged", move |r| {
        if source.load(Ordering::Relaxed) {
            return Err("bad page checksum".into());
        }
        let data = subdivided_quad(8, if r.mesh == 0 { 0.5 } else { -0.5 });
        Ok(data[r.page * 192..(r.page + 1) * 192].to_vec())
    })?;
    ui.set_extensions(vec![gpu.name().into()]);
    let actor = Actor {
        position: [0.75, 0., 1.25],
        radius: 1.6,
        scale: 0.23,
        ..Default::default()
    };
    let show = |mesh| {
        gpu.submit_scene(
            Frame {
                actors: vec![actor],
                ambient: [1.; 3],
                ..Default::default()
            },
            vec![Instance {
                mesh,
                ..Default::default()
            }],
        )
    };
    let mut draw = |mesh: u32| -> TestResult<(Statistics, WorldHit)> {
        let before = gpu.statistics().geometry_page_uploads;
        let pick = gpu.pick(ray(0.75), &[])?;
        renderer.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())?;
        let after = gpu.statistics();
        assert!(after.geometry_page_uploads - before <= 1);
        assert!(after.geometry_resident_pages <= 2);
        assert_eq!(after.native_shadow_casters, 1);
        let Poll::Ready(Ok(Some(hit))) = pick.poll() else {
            return Err(format!("no hit during streaming: {after:?}").into());
        };
        assert!((mesh * 2..=mesh * 2 + 1).contains(&hit.geometry));
        Ok((after, hit))
    };
    for mesh in [0, 1] {
        show(mesh)?;
        let mut partial = false;
        let mut ready = false;
        for _ in 0..80 {
            let (s, hit) = draw(mesh)?;
            if hit.geometry == mesh * 2 {
                assert!(partial);
                assert_eq!(s.geometry_resident_pages, 2);
                assert!(
                    (hit.distance - (3.75 + if mesh == 0 { -0.115 } else { 0.115 })).abs() < 0.001
                );
                ready = true;
                break;
            }
            partial |= s.geometry_resident_pages == 1;
            assert!((hit.distance - 3.75).abs() < 0.001);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(ready);
    }
    assert!(gpu.statistics().geometry_evictions >= 2);
    gpu.release_gpu();
    fail.store(true, Ordering::Relaxed);
    show(0)?;
    for _ in 0..50 {
        let (s, hit) = draw(0)?;
        assert_eq!(hit.geometry, 1);
        if s.geometry_failures > 0 && !s.geometry_loading {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let s = gpu.statistics();
    assert!(s.geometry_failures > 0 && !s.geometry_loading);
    assert_eq!(s.geometry_error.as_deref(), Some("bad page checksum"));
    assert_eq!(s.geometry_resident_pages, 0);
    fail.store(false, Ordering::Relaxed);
    gpu.reset_stream();
    let mut recovered = false;
    for _ in 0..80 {
        let (s, hit) = draw(0)?;
        if hit.geometry == 0 {
            assert_eq!(s.geometry_error, None);
            recovered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(recovered);
    Ok(())
}

fn quad_world(name: &str, coarse: Vec<Vertex>) -> TestResult<GpuWorld> {
    meshlet_world(
        name,
        coarse.clone(),
        vec![Geometry {
            vertices: coarse,
            lods: vec![],
        }],
    )
}
fn meshlet_world(name: &str, coarse: Vec<Vertex>, meshes: Vec<Geometry>) -> TestResult<GpuWorld> {
    let gpu = GpuWorld::register_scene(
        name,
        Batch {
            vertices: coarse,
            capacity: 2,
            skin: Skin::Baked {
                joints: 1,
                palette: vec![Joint::default()],
            },
            texture: VirtualTexture {
                side: 1,
                edge: 1,
                slots: 2,
                uploads_per_frame: 1,
                root: vec![255; 4],
            },
            volume: Volume {
                origin: [-4.; 3],
                size: [9; 3],
                spacing: 1.,
                bounces: 2,
                reflectance: 0.6,
            },
        },
        GpuScene {
            meshlets: true,
            meshes,
            ..Default::default()
        },
        |_| Ok(None),
    )?;

    Ok(gpu)
}

#[test]
fn gpu_partial_pages_draw_only_the_root_then_match_eager_pixels() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    let mut fine = subdivided_quad(8, 0.);
    for v in &mut fine {
        v.position[1] *= 0.5;
    }
    let direct = quad_world("geometry/eager", fine.clone())?;
    let root = quad_world("geometry/root", subdivided_quad(1, 0.))?;
    let stream = paging_fixture("geometry/stream", move |r| {
        Ok(fine[r.page * 192..r.page * 192 + 192].to_vec())
    })?;
    let mut draw = |gpu: &GpuWorld| -> TestResult<Vec<u8>> {
        app.set_extensions(vec![gpu.name().to_owned()]);
        Ok(renderer
            .snapshot(&app.render_shared(), 160, 128, 1., &Interaction::default())?
            .rgba
            .to_vec())
    };
    for gpu in [&root, &direct, &stream] {
        gpu.set_native_shadows(false)?;
        gpu.submit(Frame {
            actors: vec![Actor {
                position: [0.75, 0., 1.25],
                scale: 0.23,
                radius: 1.6,
                ..Default::default()
            }],
            ambient: [1.; 3],
            ..Default::default()
        })?;
    }
    let tint = WorldMaterial {
        albedo: [0.2, 0.8, 0.5],
        ..Default::default()
    };
    assert!(direct.set_stream_material(tint).is_err());
    stream.set_stream_material(tint)?;
    for (gpu, count) in [(&root, 2), (&direct, 128)] {
        gpu.set_materials(
            vec![tint],
            &[MaterialRange {
                mesh: 0,
                lod: 0,
                triangles: 0..count,
                material: 0,
            }],
        )?;
    }
    let full = draw(&direct)?;
    let coarse = draw(&root)?;
    assert_ne!(full, coarse);
    let mut partial = false;
    for _ in 0..64 {
        let pixels = draw(&stream)?;
        let s = stream.statistics();
        if s.geometry_resident_levels == 1 {
            assert!(partial);
            assert_eq!(pixels, full);
            direct.update_material(0, WorldMaterial::default())?;
            stream.update_material(0, WorldMaterial::default())?;
            let changed = draw(&direct)?;
            assert_ne!(changed, full);
            assert_eq!(draw(&stream)?, changed);
            return Ok(());
        }
        partial |= s.geometry_resident_pages == 1;
        assert_eq!(pixels, coarse);
        std::thread::sleep(Duration::from_millis(1));
    }
    Err("stream never published the fine quadrant".into())
}

#[test]
fn ordered_color_raster_keeps_large_and_subpixel_fragments_in_original_order() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut ui = SceneExtensionProbe::new();
    ui.set_actor(false);
    let make = |path: TrianglePath, name: &str| -> TestResult<GpuWorld> {
        let mut v = subdivided_quad(1, 0.);
        // One large triangle on the left. The second triangle covers the
        // center of pixel (48,39) in a 96x80 perspective viewport.
        for (point, xy) in v.iter_mut().zip([
            [-1., -1.],
            [-0.3, -0.8],
            [-0.4, 0.7],
            [0.004, 0.004],
            [0.035, 0.004],
            [0.0194, 0.035],
        ]) {
            point.position = [xy[0], xy[1], 0.];
        }
        let w = meshlet_world(name, v, vec![])?;
        let root = Cluster {
            center: [0.; 3],
            radius: 1.5,
            vertices: 6,
            error: 0.,
            children: None,
        };
        w.set_geometry_stream(
            GeometryStream::clustered(
                GeometryBudget {
                    pages: 1,
                    uploads_per_frame: 1,
                },
                vec![root],
                1.,
                |_| unreachable!(),
            )?
            .with_triangle_path(path),
        )?;
        w.set_cluster_occlusion(ClusterOcclusion::Viewport)?;
        w.submit(Frame {
            actors: vec![Actor {
                position: [0., 0., 1.25],
                scale: 1.,
                radius: 1.6,
                ..Default::default()
            }],
            ambient: [1.; 3],
            ..Default::default()
        })?;
        Ok(w)
    };
    let native = make(TrianglePath::Hardware, "triangle/direct")?;
    let mixed = make(TrianglePath::Hybrid, "triangle/mixed")?;
    ui.set_extensions(vec![native.name().into()]);
    let original = renderer.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())?;
    assert_ne!(
        &original.rgba[(39 * 96 + 48) * 4..(39 * 96 + 49) * 4],
        &original.rgba[..4],
        "expected an opaque single pixel in the hardware reference"
    );
    ui.set_extensions(vec![mixed.name().into()]);
    for tick in 0..8 {
        ui.set_extension_revision(tick);
        let actual = renderer.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())?;
        let s = mixed.statistics();
        assert!(s.last_error.is_none(), "{s:?}");
        assert!(
            actual.rgba == original.rgba,
            "mismatched pixels: {}",
            actual
                .rgba
                .chunks_exact(4)
                .zip(original.rgba.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count()
        );
        if s.micro_samples > 0 {
            break;
        }
    }
    let stats = mixed.statistics();
    assert_eq!(
        (stats.ordered_triangles, stats.micro_samples),
        (2, 1),
        "{stats:?}"
    );
    ui.set_msaa(true);
    let aa = renderer.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())?;
    ui.set_extensions(vec![native.name().into()]);
    assert!(
        aa.rgba
            == renderer
                .snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())?
                .rgba
    );
    Ok(())
}

#[test]
fn cluster_cut_has_no_crack_and_pick_uses_the_drawn_sibling_pair() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    let half = |x: f32, side: u32| {
        let mut result = subdivided_quad(side, 0.);
        for v in &mut result {
            v.position[0] = v.position[0] * 0.5 + x;
        }
        result
    };
    let pinned = || [half(-0.5, 1), half(0.5, 1)].concat();
    let reference = meshlet_world("cut/reference", pinned(), vec![])?;
    let gpu = meshlet_world("cut/stream", pinned(), vec![])?;
    let root = |x, first, score| Cluster {
        center: [x, 0., 0.],
        radius: 1.13,
        error: score,
        vertices: 6,
        children: Some(first),
    };
    let leaf = |x, y| Cluster {
        center: [x, y, 0.],
        radius: 0.72,
        error: 0.,
        vertices: 12,
        children: None,
    };
    let nodes = vec![
        root(-0.5, 2, 1.),
        root(0.5, 4, 0.5),
        leaf(-0.5, -0.5),
        leaf(-0.5, 0.5),
        leaf(0.5, -0.5),
        leaf(0.5, 0.5),
    ];
    gpu.set_geometry_stream(GeometryStream::clustered(
        GeometryBudget {
            pages: 1,
            uploads_per_frame: 1,
        },
        nodes,
        0.01,
        move |page| {
            if page != 0 {
                return Err("lower-priority side should not evict the retained half".into());
            }
            Ok(half(-0.5, 2))
        },
    )?)?;
    let actor = Actor {
        position: [0.75, 0., 1.25],
        scale: 0.23,
        radius: 1.6,
        ..Default::default()
    };
    for g in [&reference, &gpu] {
        g.submit(Frame {
            actors: vec![actor],
            ambient: [1.; 3],
            ..Default::default()
        })?;
    }
    app.set_extensions(vec![reference.name().into()]);
    let flat = renderer.snapshot(&app.render_shared(), 160, 128, 1., &Interaction::default())?;
    app.set_extensions(vec![gpu.name().into()]);
    let mut settled = false;
    for _ in 0..80 {
        let left = gpu.pick(ray(0.65), &[])?;
        let right = gpu.pick(ray(0.85), &[])?;
        let image =
            renderer.snapshot(&app.render_shared(), 160, 128, 1., &Interaction::default())?;
        assert_eq!(flat.rgba, image.rgba);
        let s = gpu.statistics();
        assert!(s.geometry_resident_pages <= 1);
        let Poll::Ready(Ok(Some(a))) = left.poll() else {
            return Err("left side disappeared".into());
        };
        let Poll::Ready(Ok(Some(b))) = right.poll() else {
            return Err("right side disappeared".into());
        };
        assert_eq!(b.triangle / 32, 1);
        if s.geometry_resident_pages == 0 {
            assert_eq!(a.triangle / 32, 0);
        } else {
            assert!((2..=3).contains(&(a.triangle / 32)));
        }
        if s.cluster_mixed_instances > 0 {
            assert_eq!((s.cluster_selected, s.cluster_missing_splits), (3, 1));
            assert_eq!(s.geometry_page_uploads, 1);
            settled = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(settled);
    gpu.release_gpu();
    assert_eq!(gpu.statistics().cluster_selected, 0);
    Ok(())
}

#[test]
fn cluster_depth_uses_the_visible_cut_and_preserves_color() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    let make = |name: &str, enabled: bool| -> TestResult<GpuWorld> {
        let mut rear = subdivided_quad(1, -0.5);
        for v in &mut rear {
            v.position[0] *= 0.06;
            v.position[1] *= 0.06;
        }
        let gpu = meshlet_world(name, [subdivided_quad(1, 0.), rear].concat(), vec![])?;
        let node = |z, radius| Cluster {
            center: [0., 0., z],
            radius,
            error: 0.,
            vertices: 6,
            children: None,
        };
        gpu.set_geometry_stream(GeometryStream::clustered(
            GeometryBudget {
                pages: 1,
                uploads_per_frame: 1,
            },
            vec![node(0., 1.5), node(-0.5, 0.1)],
            1.,
            |_| panic!("no pages expected"),
        )?)?;
        gpu.set_cluster_occlusion(if enabled {
            ClusterOcclusion::Always
        } else {
            ClusterOcclusion::Disabled
        })?;
        if enabled {
            assert!(gpu.set_single_sided(true).is_err());
        }
        gpu.submit(Frame {
            actors: vec![Actor {
                position: [0., 0., 1.25],
                scale: 1.2,
                radius: 1.6,
                ..Default::default()
            }],
            ambient: [1.; 3],
            ..Default::default()
        })?;
        Ok(gpu)
    };
    let reference = make("cut/flat", false)?;
    let gpu = make("cut/hiz", true)?;
    app.set_extensions(vec![reference.name().into()]);
    let flat = renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
    app.set_extensions(vec![gpu.name().into()]);
    for frame in 1..=12 {
        app.set_extension_revision(frame);
        let actual =
            renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
        assert_eq!(flat.rgba, actual.rgba);
        if gpu.statistics().rejected_hiz > 0 {
            break;
        }
    }
    let s = gpu.statistics();
    assert!(s.depth_builds > 0, "{:?}", s.last_error);
    let bytes = renderer.world_memory_usage().cluster_depth_bytes;
    assert!(bytes > 0);
    let second = make("cut/hiz/second", true)?;
    app.set_extensions(vec![gpu.name().into(), second.name().into()]);
    renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
    assert!(second.statistics().depth_builds > 0);
    assert_eq!(renderer.world_memory_usage().cluster_depth_bytes, bytes);
    app.set_extensions(vec![gpu.name().into()]);
    second.release_gpu();
    assert_eq!(renderer.world_memory_usage().cluster_depth_bytes, bytes);
    assert_eq!(
        (s.rejected_hiz, s.visible_meshlets, s.submitted_triangles),
        (1, 1, 2)
    );
    app.set_msaa(true);
    let previous = s.depth_builds;
    renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
    assert_eq!(gpu.statistics().depth_builds, previous);
    assert_eq!(renderer.world_memory_usage().cluster_depth_bytes, 0);
    let adaptive = make("cut/adaptive", false)?;
    adaptive.set_cluster_occlusion(ClusterOcclusion::Adaptive)?;
    app.set_msaa(false);
    app.set_extensions(vec![adaptive.name().into()]);
    for i in 0..10 {
        adaptive.submit(Frame {
            actors: vec![Actor {
                position: [0.001 * i as f32, 0., 1.25],
                scale: 1.2,
                radius: 1.6,
                ..Default::default()
            }],
            ambient: [1.; 3],
            ..Default::default()
        })?;
        let image = renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
        if i == 0 {
            assert!(image.rgba == flat.rgba);
        }
    }
    assert_eq!(
        adaptive.statistics().depth_builds,
        1,
        "a tiny batch should back off"
    );
    Ok(())
}

#[test]
fn adaptive_cluster_depth_keeps_testing_a_dense_occluded_batch() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut ui = SceneExtensionProbe::new();
    ui.set_actor(false);
    let mut vertices = subdivided_quad(1, 0.);
    let node = |z, radius| Cluster {
        center: [0., 0., z],
        radius,
        vertices: 6,
        error: 0.,
        children: None,
    };
    let mut nodes = vec![node(0., 1.5)];
    for i in 0..48 {
        let z = -0.3 - i as f32 * 0.01;
        let mut rear = subdivided_quad(1, z);
        for v in &mut rear {
            v.position[0] *= 0.05;
            v.position[1] *= 0.05;
        }
        vertices.extend(rear);
        nodes.push(node(z, 0.1));
    }
    let world = meshlet_world("cut/occluded", vertices, vec![])?;
    world.set_geometry_stream(GeometryStream::clustered(
        GeometryBudget {
            pages: 1,
            uploads_per_frame: 1,
        },
        nodes,
        1.,
        |_| unreachable!(),
    )?)?;
    world.set_cluster_occlusion(ClusterOcclusion::Adaptive)?;
    ui.set_extensions(vec![world.name().into()]);
    for frame in 0..15 {
        world.submit(Frame {
            actors: vec![Actor {
                position: [0.001 * frame as f32, 0., 1.25],
                scale: 1.2,
                radius: 1.6,
                ..Default::default()
            }],
            ambient: [1.; 3],
            ..Default::default()
        })?;
        renderer.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())?;
    }
    let s = world.statistics();
    assert!(
        s.depth_builds >= 8,
        "dense occlusion was not retained: {s:?}"
    );
    assert_eq!(
        (s.rejected_hiz, s.visible_meshlets, s.submitted_triangles),
        (48, 1, 2)
    );
    Ok(())
}

#[test]
fn viewport_hiz_shares_one_pyramid_and_removing_an_occluder_restores_static_geometry() -> TestResult
{
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut ui = SceneExtensionProbe::new();
    ui.set_actor(false);
    let make = |name: &str, z: f32, scale: f32, tint| -> TestResult<GpuWorld> {
        let w = meshlet_world(name, subdivided_quad(1, 0.), vec![])?;
        w.set_geometry_stream(GeometryStream::clustered(
            GeometryBudget {
                pages: 1,
                uploads_per_frame: 1,
            },
            vec![Cluster {
                center: [0.; 3],
                radius: 1.5,
                error: 0.,
                vertices: 6,
                children: None,
            }],
            1.,
            |_| unreachable!(),
        )?)?;
        w.set_cluster_occlusion(ClusterOcclusion::Viewport)?;
        w.submit(Frame {
            actors: vec![Actor {
                position: [0., 0., z],
                scale,
                tint,
                radius: 1.6,
                ..Default::default()
            }],
            ambient: [1.; 3],
            ..Default::default()
        })?;
        Ok(w)
    };
    let front = make("depth/front", 1.25, 1.2, [0.9, 0., 0.])?;
    let rear = make("depth/rear", 0.65, 0.08, [0., 0.9, 0.])?;
    let draw = |r: &mut Renderer, u: &SceneExtensionProbe| {
        r.snapshot(&u.render_shared(), 96, 80, 1., &Interaction::default())
    };
    ui.set_extensions(vec![rear.name().into()]);
    let open = draw(&mut renderer, &ui)?;
    for i in 0..6 {
        let order = if i % 2 == 0 {
            vec![front.name().into(), rear.name().into()]
        } else {
            vec![rear.name().into(), front.name().into()]
        };
        ui.set_extensions(order);
        let a = front.pick(ray(if i % 2 == 0 { 0. } else { 0.019 }), &[])?;
        let b = rear.pick(ray(0.019), &[])?;
        let before = front.statistics().depth_builds + rear.statistics().depth_builds;
        let covered = draw(&mut renderer, &ui)?;
        assert!(covered.rgba != open.rgba);
        assert_eq!(
            front.statistics().depth_builds + rear.statistics().depth_builds,
            before + 1
        );
        let f = a.poll();
        assert!(
            matches!(f, Poll::Ready(Ok(Some(_)))),
            "front {i} {f:?} {:?}",
            front.statistics()
        );
        assert!(matches!(b.poll(), Poll::Ready(Ok(None))));
    }
    assert_eq!(rear.statistics().rejected_hiz, 1);
    ui.set_extensions(vec![rear.name().into()]);
    let b = rear.pick(ray(0.019), &[])?;
    assert!(draw(&mut renderer, &ui)?.rgba == open.rgba);
    assert!(matches!(b.poll(), Poll::Ready(Ok(Some(_)))));
    assert!(rear.statistics().last_error.is_none());
    Ok(())
}

#[test]
fn opening_a_gap_in_resident_geometry_reveals_the_rear_piece() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    let mut rear = subdivided_quad(1, -0.5);
    for v in &mut rear {
        v.position[0] *= 0.06;
        v.position[1] *= 0.06;
    }
    let roots = [subdivided_quad(1, 0.), rear.clone()].concat();
    let strip = |x: f32| {
        let mut strip = subdivided_quad(1, 0.);
        for v in &mut strip {
            v.position[0] = 0.3 * v.position[0] + x;
        }
        strip
    };
    let strips = [strip(-0.7), strip(0.7)].concat();
    let reference = meshlet_world(
        "cut/open-reference",
        [strips.clone(), rear].concat(),
        vec![],
    )?;
    let w = meshlet_world("cut/open-door", roots, vec![])?;
    let leaf = |x, z, radius| Cluster {
        center: [x, 0., z],
        radius,
        vertices: 6,
        children: None,
        error: 0.,
    };
    let root = Cluster {
        children: Some(2),
        error: 1.,
        ..leaf(0., 0., 1.5)
    };
    w.set_geometry_stream(GeometryStream::clustered(
        GeometryBudget {
            pages: 1,
            uploads_per_frame: 1,
        },
        vec![
            root,
            leaf(0., -0.5, 0.1),
            leaf(-0.7, 0., 1.1),
            leaf(0.7, 0., 1.1),
        ],
        1.,
        move |_| Ok(strips.clone()),
    )?)?;
    w.set_cluster_occlusion(ClusterOcclusion::Always)?;
    for gpu in [&reference, &w] {
        gpu.submit(Frame {
            actors: vec![Actor {
                position: [0., 0., 1.25],
                scale: 1.2,
                radius: 1.6,
                ..Default::default()
            }],
            ambient: [1.; 3],
            ..Default::default()
        })?;
    }
    app.set_extensions(vec![reference.name().into()]);
    let flat = renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
    app.set_extensions(vec![w.name().into()]);
    for i in 0..50 {
        app.set_extension_revision(i);
        let hit = w.pick(ray(0.), &[])?;
        let draw = renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
        if w.statistics().geometry_page_uploads > 0 {
            assert!(draw.rgba == flat.rgba, "stale proxy depth hid the opening");
            let Poll::Ready(Ok(Some(h))) = hit.poll() else {
                return Err("gap should reveal a pickable triangle".into());
            };
            assert_eq!(h.triangle / 32, 1);
            return Ok(());
        }
        assert!(draw.rgba != flat.rgba);
        std::thread::sleep(Duration::from_millis(1));
    }
    Err("door page never loaded".into())
}

#[test]
fn paired_cluster_roots_publish_once_and_preserve_the_complete_surface() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    let w = meshlet_world("cut/dag", subdivided_quad(1, 0.), vec![])?;
    let parent = Cluster {
        center: [0.; 3],
        radius: 1.5,
        vertices: 3,
        error: 1.,
        children: Some(2),
    };
    let child = Cluster {
        vertices: 12,
        children: None,
        error: 0.,
        ..parent
    };
    let budget = GeometryBudget {
        pages: 1,
        uploads_per_frame: 1,
    };
    let invalid = Cluster {
        radius: 0.5,
        ..parent
    };
    assert!(
        GeometryStream::cluster_dag(
            budget,
            vec![parent, invalid, child, child],
            1.,
            |_| unreachable!()
        )
        .is_err()
    );
    w.set_geometry_stream(GeometryStream::cluster_dag(
        budget,
        vec![parent, parent, child, child],
        1.,
        |i| {
            if i != 0 {
                return Err("co-parent requested a second page".into());
            }
            Ok(subdivided_quad(2, 0.))
        },
    )?)?;
    w.set_cluster_occlusion(ClusterOcclusion::Always)?;
    app.set_extensions(vec![w.name().into()]);
    w.submit(Frame {
        actors: vec![Actor {
            position: [0., 0., 1.25],
            scale: 0.7,
            radius: 1.5,
            ..Default::default()
        }],
        ambient: [1.; 3],
        ..Default::default()
    })?;
    let mut first = None;
    for i in 0..50 {
        app.set_extension_revision(i);
        let draw = renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
        assert_eq!(first.get_or_insert_with(|| draw.rgba.clone()), &draw.rgba);
        let s = w.statistics();
        if s.submitted_triangles == 8
            && s.cluster_missing_splits == 0
            && s.geometry_page_uploads == 1
        {
            assert_eq!(
                (
                    s.geometry_failures,
                    s.geometry_requested,
                    s.cluster_selected
                ),
                (0, 1, 2)
            );
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Err("shared refinement never published".into())
}

#[test]
fn virtual_shadow_pages_cache_and_fall_back_to_the_native_map() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_world_shadows(true);
    let w = meshlet_world("cut/shadow", subdivided_quad(1, 0.), vec![])?;
    w.set_native_shadows(true)?;
    assert!(w.set_virtual_shadows(true).is_err());
    let node = Cluster {
        center: [0.; 3],
        radius: 1.5,
        vertices: 6,
        error: 0.,
        children: None,
    };
    w.set_geometry_stream(GeometryStream::clustered(
        GeometryBudget {
            pages: 1,
            uploads_per_frame: 1,
        },
        vec![node],
        1.,
        |_| unreachable!(),
    )?)?;
    w.set_virtual_shadows(true)?;
    app.set_extensions(vec![w.name().into()]);
    w.submit(Frame {
        actors: vec![Actor {
            position: [0.75, 0., 1.25],
            scale: 0.23,
            radius: 1.6,
            ..Default::default()
        }],
        ambient: [1.; 3],
        ..Default::default()
    })?;
    let draw = |r: &mut Renderer, ui: &SceneExtensionProbe| {
        r.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())
    };
    w.focus_lighting(Some([0., 0., 0.]))?;
    let before = renderer.scene_shadow_passes();
    let fine = draw(&mut renderer, &app)?;
    let first = renderer.scene_shadow_passes();
    assert_eq!(first - before, 2, "{:?}", w.statistics().last_error);
    app.set_extension_revision(1);
    assert_eq!(draw(&mut renderer, &app)?.rgba, fine.rgba);
    assert_eq!(renderer.scene_shadow_passes(), first);
    assert_eq!(w.statistics().virtual_shadow_draws, 1);
    w.focus_lighting(Some([500., 0., 0.]))?;
    let base = draw(&mut renderer, &app)?;
    assert_eq!(
        renderer.scene_shadow_passes(),
        first,
        "base view must stay cached"
    );
    w.focus_lighting(Some([0., 0., 0.]))?;
    assert_eq!(draw(&mut renderer, &app)?.rgba, fine.rgba);
    assert_eq!(renderer.scene_shadow_passes(), first + 1);
    w.set_native_shadows(false)?;
    assert!(
        base.rgba != draw(&mut renderer, &app)?.rgba,
        "base silhouette lost"
    );
    Ok(())
}

#[test]
fn shadow_pages_follow_gpu_receivers_when_focus_is_outside_the_light() -> TestResult {
    let mut r = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut ui = SceneExtensionProbe::new();
    ui.set_world_shadows(true);
    let w = meshlet_world("cut/receiver-demand", subdivided_quad(1, 0.), vec![])?;
    let node = Cluster {
        center: [0.; 3],
        radius: 1.5,
        vertices: 6,
        error: 0.,
        children: None,
    };
    w.set_geometry_stream(GeometryStream::clustered(
        GeometryBudget {
            pages: 1,
            uploads_per_frame: 1,
        },
        vec![node],
        1.,
        |_| unreachable!(),
    )?)?;
    w.set_cluster_occlusion(ClusterOcclusion::Viewport)?;
    w.set_native_shadows(true)?;
    w.set_virtual_shadows(true)?;
    w.focus_lighting(Some([500., 0., 0.]))?;
    ui.set_extensions(vec![w.name().into()]);
    w.submit(Frame {
        actors: vec![Actor {
            position: [0.75, 0., 1.25],
            scale: 0.5,
            radius: 1.6,
            ..Default::default()
        }],
        ambient: [1.; 3],
        ..Default::default()
    })?;
    for tick in 0..12 {
        ui.set_extension_revision(tick);
        r.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())?;
        let stats = w.statistics();
        assert!(stats.last_error.is_none(), "{:?}", stats.last_error);
        if stats.receiver_shadow_pages > 0 && stats.virtual_shadow_draws > 0 {
            return Ok(());
        }
    }
    Err(format!("no receiver page: {:?}", w.statistics()).into())
}

#[test]
fn two_page_refinement_never_publishes_a_half_transition() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut ui = SceneExtensionProbe::new();
    ui.set_actor(false);
    let half = |x: f32, n: u32| {
        let mut v = subdivided_quad(n, 0.);
        for a in &mut v {
            a.position[0] = a.position[0] * 0.5 + x;
        }
        v
    };
    let leaf = |x| Cluster {
        center: [x, 0., 0.],
        radius: 1.2,
        vertices: 12,
        error: 0.,
        children: None,
    };
    let parent = |x, first, error| Cluster {
        vertices: 6,
        children: Some(first),
        error,
        ..leaf(x)
    };
    let nodes = vec![
        parent(-0.5, 2, 1.),
        parent(0.5, 4, 0.),
        leaf(-0.5),
        leaf(-0.5),
        leaf(0.5),
        leaf(0.5),
    ];
    let stream = GeometryStream::cluster_dag(
        GeometryBudget {
            pages: 2,
            uploads_per_frame: 1,
        },
        nodes,
        1.,
        move |i| Ok(half(if i == 0 { -0.5 } else { 0.5 }, 2)),
    )?;
    assert!(stream.clone().with_refinement_pairs(&[0, 0]).is_err());
    assert!(stream.clone().with_refinement_pairs(&[1]).is_err());
    let w = meshlet_world("cut/linked", [half(-0.5, 1), half(0.5, 1)].concat(), vec![])?;
    w.set_geometry_stream(stream.with_refinement_pairs(&[0])?)?;
    w.set_cluster_occlusion(ClusterOcclusion::Viewport)?;
    ui.set_extensions(vec![w.name().into()]);
    w.submit(Frame {
        actors: vec![Actor {
            position: [0., 0., 1.25],
            scale: 0.7,
            radius: 1.6,
            ..Default::default()
        }],
        ambient: [1.; 3],
        ..Default::default()
    })?;
    let mut partial = false;
    for tick in 0..50 {
        ui.set_extension_revision(tick);
        let a = w.pick(ray(-0.33), &[])?;
        let b = w.pick(ray(0.33), &[])?;
        renderer.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())?;
        let (Poll::Ready(Ok(Some(left))), Poll::Ready(Ok(Some(right)))) = (a.poll(), b.poll())
        else {
            return Err("missing geometry at coupled cut".into());
        };
        let resident = w.statistics().geometry_resident_pages;
        let pieces = (left.triangle / 32, right.triangle / 32);
        if resident == 2 {
            assert!(partial);
            assert!((2..4).contains(&pieces.0) && (4..6).contains(&pieces.1));
            return Ok(());
        }
        partial |= resident == 1;
        assert_eq!(pieces, (0, 1));
        std::thread::sleep(Duration::from_millis(1));
    }
    Err("two-page transition never completed".into())
}

#[test]
fn streamed_skin_uses_joint_weights_for_color_occlusion_and_picking() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut ui = SceneExtensionProbe::new();
    ui.set_actor(false);
    let vertices = |n| {
        let mut v = subdivided_quad(n, 0.);
        for p in &mut v {
            p.bones[1] = 1;
            p.weights[0] = 0.25;
            p.weights[1] = 0.75;
        }
        v
    };
    let w = GpuWorld::register_scene(
        "depth/rig",
        Batch {
            vertices: vertices(1),
            capacity: 1,
            skin: Skin::Baked {
                joints: 2,
                palette: vec![
                    Joint::default(),
                    Joint::default(),
                    Joint::default(),
                    Joint {
                        translation: [2., 0., 0.5],
                        ..Joint::default()
                    },
                ],
            },
            texture: VirtualTexture {
                side: 1,
                edge: 1,
                slots: 2,
                uploads_per_frame: 1,
                root: vec![255; 4],
            },
            volume: Volume {
                origin: [-4.; 3],
                size: [9; 3],
                spacing: 1.,
                bounces: 1,
                reflectance: 0.5,
            },
        },
        GpuScene {
            meshlets: true,
            ..Default::default()
        },
        |_| Ok(None),
    )?;
    let leaf = Cluster {
        center: [0.; 3],
        radius: 1.5,
        vertices: 12,
        children: None,
        error: 0.,
    };
    let root = Cluster {
        vertices: 6,
        children: Some(1),
        error: 1.,
        ..leaf
    };
    let stream = GeometryStream::clustered(
        GeometryBudget {
            pages: 1,
            uploads_per_frame: 1,
        },
        vec![root, leaf, leaf],
        1.,
        move |_| Ok(vertices(2)),
    )?;
    assert!(w.set_geometry_stream(stream.clone()).is_err());
    w.set_geometry_stream(stream.with_skinning()?)?;
    w.set_cluster_occlusion(ClusterOcclusion::Viewport)?;
    ui.set_extensions(vec![w.name().into()]);
    let submit = |seconds| {
        w.submit(Frame {
            actors: vec![Actor {
                position: [-0.3, 0., 1.25],
                scale: 0.4,
                radius: 3.,
                samples: 2,
                fps: 1.,
                ..Default::default()
            }],
            ambient: [1.; 3],
            seconds,
            ..Default::default()
        })
    };
    submit(0.)?;
    let draw = |r: &mut Renderer, ui: &SceneExtensionProbe| {
        r.snapshot(&ui.render_shared(), 96, 80, 1., &Interaction::default())
    };
    let first = draw(&mut renderer, &ui)?;
    for tick in 0..40 {
        ui.set_extension_revision(tick + 1);
        draw(&mut renderer, &ui)?;
        if w.statistics().geometry_resident_pages == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(w.statistics().geometry_resident_pages, 1);
    submit(1.)?;
    let hit = w.pick(ray(0.35), &[])?;
    let miss = w.pick(ray(-0.35), &[])?;
    let moved = draw(&mut renderer, &ui)?;
    assert!(first.rgba != moved.rgba);
    let Poll::Ready(Ok(Some(h))) = hit.poll() else {
        return Err("animated child not hit".into());
    };
    assert!((h.distance - 3.6).abs() < 0.001 && h.triangle >= 32);
    assert!(matches!(miss.poll(), Poll::Ready(Ok(None))));
    assert!(!w.statistics().rigid);
    Ok(())
}

#[test]
fn cluster_provider_rejects_duplicate_parents_before_reading_data() {
    let parent = Cluster {
        center: [0.; 3],
        radius: 1.,
        vertices: 3,
        error: 1.,
        children: Some(2),
    };
    let leaf = Cluster {
        children: None,
        error: 0.,
        ..parent
    };
    let budget = GeometryBudget {
        pages: 2,
        uploads_per_frame: 1,
    };
    assert!(
        GeometryStream::clustered(budget, vec![parent, parent, leaf, leaf], 1., |_| panic!(
            "unexpected page request"
        ))
        .is_err()
    );
    assert!(
        GeometryStream::clustered(
            budget,
            vec![
                Cluster {
                    children: Some(0),
                    ..parent
                },
                leaf
            ],
            1.,
            |_| panic!("unexpected page request")
        )
        .is_err()
    );
}

#[test]
fn cluster_arena_lends_pages_without_aliasing_or_charging_twice() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    let half = |x: f32, z: f32, n: u32| {
        let mut verts = subdivided_quad(n, z);
        for v in &mut verts {
            v.position[0] = v.position[0] * 0.5 + x;
        }
        verts
    };
    let make = |name: &str, z: f32| -> TestResult<GpuWorld> {
        let w = meshlet_world(name, [half(-0.5, 0., 1), half(0.5, 0., 1)].concat(), vec![])?;
        let root = |first| Cluster {
            center: [0.; 3],
            radius: 1.6,
            error: 1.,
            vertices: 6,
            children: Some(first),
        };
        let leaf = Cluster {
            vertices: 12,
            children: None,
            error: 0.,
            ..root(0)
        };
        let nodes = vec![root(2), root(4), leaf, leaf, leaf, leaf];
        w.set_geometry_stream(GeometryStream::clustered(
            GeometryBudget {
                pages: 1,
                uploads_per_frame: 1,
            },
            nodes,
            0.01,
            move |key| Ok(half(if key == 0 { -0.5 } else { 0.5 }, z, 2)),
        )?)?;
        Ok(w)
    };
    let a = make("pool/left", 0.5)?;
    let b = make("pool/right", -0.5)?;
    assert!(GpuWorld::share_cluster_pool(&[&a, &a], 1).is_err());
    GpuWorld::share_cluster_pool(&[&a, &b], 1)?;
    app.set_extensions(vec![a.name().into(), b.name().into()]);
    let show = |world: &GpuWorld, x| {
        world.submit(Frame {
            actors: vec![Actor {
                position: [x, 0., 1.25],
                scale: 0.23,
                radius: 1.6,
                ..Default::default()
            }],
            ambient: [1.; 3],
            ..Default::default()
        })
    };
    assert!(a.set_geometry_lookahead([f32::NAN, 0., 0.]).is_err());
    show(&a, 100.)?;
    show(&b, 100.)?;
    a.set_geometry_lookahead([99.25, 0., 0.])?;
    let mut previous = 0;
    for _ in 0..100 {
        renderer.snapshot(&app.render_shared(), 160, 128, 1., &Interaction::default())?;
        let s = a.statistics();
        assert_eq!(
            s.cluster_selected, 0,
            "prediction must not draw a future view"
        );
        assert!(s.geometry_page_uploads - previous <= 1);
        previous = s.geometry_page_uploads;
        if s.predicted_uploads == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(a.statistics().predicted_uploads, 2);
    a.set_geometry_lookahead([0.; 3])?;
    for (active, other, z) in [(&a, &b, 0.5f32), (&b, &a, -0.5), (&a, &b, 0.5)] {
        show(active, 0.75)?;
        show(other, 100.)?;
        let mut loaded = false;
        for _ in 0..100 {
            let hit = active.pick(ray(0.65), &[])?;
            renderer.snapshot(&app.render_shared(), 160, 128, 1., &Interaction::default())?;
            let x = active.statistics();
            let y = other.statistics();
            assert!(x.geometry_resident_pages + y.geometry_resident_pages <= 2);
            let writes = x.geometry_page_uploads + y.geometry_page_uploads;
            assert!(writes - previous <= 1);
            previous = writes;
            assert_eq!(
                renderer.world_memory_usage().cluster_pool_bytes,
                (24 + 2 * 192) * 112
            );
            let Poll::Ready(Ok(Some(hit))) = hit.poll() else {
                return Err("cluster pool lost a visible mesh".into());
            };
            if x.geometry_resident_pages == 2 && x.cluster_selected != 0 {
                if std::ptr::eq(active, &a) {
                    assert_eq!(x.predicted_hits, 2);
                }
                assert_eq!(y.geometry_resident_pages, 0);
                assert!((hit.distance - (3.75 - z * 0.23)).abs() < 0.001);
                loaded = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(loaded);
    }
    a.release_gpu();
    assert_ne!(renderer.world_memory_usage().cluster_pool_bytes, 0);
    b.release_gpu();
    assert_eq!(renderer.world_memory_usage().cluster_pool_bytes, 0);
    Ok(())
}

#[test]
fn rigid_mesh_sets_share_one_batch_and_reject_out_of_range_bindings() -> TestResult {
    use xrack::{engine::RenderAsset, scene3d::Mesh3D};
    assert!(RenderAsset::rigid_set([]).is_err());
    let mut rt = GameRuntime::new(GameApp::new(DT)?);
    rt.render.add_asset(
        7,
        RenderAsset::rigid_set([Mesh3D::Box, Mesh3D::Sphere])?.capacity(2),
    )?;
    let a = rt.app.world.spawn((model(), RenderStyle::default()));
    let b = rt.app.world.spawn((
        model(),
        RenderStyle {
            binding: Instance {
                mesh: 1,
                ..Default::default()
            },
            ..Default::default()
        },
    ));
    let sample = rt.step()?;
    assert_eq!((sample.render.visible, sample.render.batches), (2, 1));
    let slots = [a, b].map(|e| rt.render.slot(e).unwrap());
    assert_eq!(slots[0].batch, slots[1].batch);
    rt.app.world.get_mut::<RenderStyle>(b).unwrap().binding.mesh = 2;
    let mut published = Vec::new();
    let step = xrack::game::GameSession::run_steps(&mut rt, 2, |_, clock| published.push(clock));
    assert!(matches!(step, Err(xrack::game::GameError::Presentation(_))));
    assert_eq!(published, [sample.time.next_tick()?]);
    assert_eq!(rt.app.time(), published[0]);
    assert_eq!([a, b].map(|e| rt.render.slot(e).unwrap()), slots);
    rt.app.world.get_mut::<RenderStyle>(b).unwrap().binding.mesh = 0;
    let retried = rt.advance(Duration::ZERO)?;
    assert_eq!(retried.time, published[0]);
    assert_eq!(retried.step.steps, 0);
    assert_eq!(retried.render.visible, 2);
    assert_eq!(rt.step()?.render.visible, 2);
    Ok(())
}

#[test]
fn foliage_moves_without_actor_uploads_and_backlighting_is_opt_in() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let world = fixture("engine/foliage-response", 4)?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    app.set_extensions(vec![world.name().into()]);
    let mut draw = || {
        renderer
            .snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())
            .map(|s| s.rgba)
    };
    world.submit(Frame {
        actors: vec![Actor {
            position: [0., 0., 1.25],
            scale: 0.58,
            radius: 1.5,
            ..Default::default()
        }],
        lights: vec![PointLight {
            position: [0., 0., 0.],
            radius: 4.,
            power: [1.; 3],
        }],
        ambient: [0.15; 3],
        ..Default::default()
    })?;
    let baseline = draw()?;
    let response = SurfaceResponse {
        transmission: 0.8,
        ..Default::default()
    };
    world.set_surface_response(response)?;
    let lit = draw()?;
    assert!(
        world.statistics().last_error.is_none(),
        "{:?}",
        world.statistics()
    );
    assert!(
        baseline != lit,
        "No leaf transmission. Center pixels {:?} and {:?}, stats {:?}",
        &baseline[15552..15556],
        &lit[15552..15556],
        world.statistics()
    );
    assert!(
        world
            .set_surface_response(SurfaceResponse {
                wind_xz: [1., 0.],
                ..response
            })
            .is_err()
    );
    assert_eq!(lit, draw()?);
    assert!(world.set_indirect_history(f32::NAN).is_err());
    let windy = SurfaceResponse {
        wind_xz: [0.45, 0.],
        bend_height: 1.,
        wind_hz: 1.,
        light_radius: 0.2,
        sheen: 0.4,
        indirect_response: 0.8,
        ..response
    };
    world.set_surface_response(windy)?;
    let start = draw()?;
    let before = world.statistics().actor_bytes;
    world.set_time(0.25)?;
    let moved = draw()?;
    assert!(start != moved, "No wind movement");
    assert_eq!(world.statistics().actor_bytes, before);
    world.set_surface_response(Default::default())?;
    assert_eq!(baseline, draw()?);
    assert!(world.statistics().last_error.is_none());
    Ok(())
}

#[test]
fn gpu_cloth_deforms_the_draw_and_pick_stream_once_and_releases_its_budget() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let base = renderer.world_memory_usage().reserved_bytes;
    let make = |name: &str, size| {
        GpuWorld::register_cloth(
            name,
            ClothGrid {
                size,
                width: 2.,
                length: 2.,
            },
            Volume {
                origin: [-4.; 3],
                spacing: 1.,
                size: [9; 3],
                bounces: 2,
                reflectance: 0.7,
            },
            VirtualTexture {
                side: 1,
                edge: 1,
                slots: 2,
                uploads_per_frame: 1,
                root: vec![255; 4],
            },
            |_| Ok(None),
        )
    };
    assert!(make("engine/invalid-cloth", [16, 17]).is_err());
    let panel = make("engine/cloth", [11, 9])?;
    let mut app = SceneExtensionProbe::new();
    app.set_extensions(vec![panel.name().into()]);
    app.set_world_shadows(true);
    panel.set_native_shadows(true)?;
    panel.submit(Frame {
        actors: vec![Actor {
            position: [0., 0., 1.25],
            scale: 0.6,
            radius: 4.,
            ..Default::default()
        }],
        ambient: [1.; 3],
        ..Default::default()
    })?;
    let shot = |renderer: &mut Renderer| {
        renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())
    };
    renderer.set_world_lighting_limit(0)?;
    shot(&mut renderer)?;
    assert!(
        panel
            .statistics()
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("World lighting requires"))
    );
    assert_eq!(renderer.world_memory_usage().reserved_bytes, base);
    assert_eq!(renderer.world_memory_usage().lighting_bytes, 0);
    renderer.set_world_lighting_limit(1 << 20)?;
    panel.release_gpu();
    let start = shot(&mut renderer)?;
    assert!(renderer.world_memory_usage().lighting_bytes > 0);
    assert!(renderer.set_world_lighting_limit(0).is_err());
    let step = ClothStep {
        anchors: [[-1., 1., 0.], [1., 1., 0.]],
        acceleration: [1., -9.8, 8.],
        floor: -2.,
        seconds: 1. / 30.,
        contacts: vec![ClothCapsule {
            start: [0., -0.55, -0.15],
            end: [0., 0.6, -0.15],
            radius: 0.6,
        }],
    };
    let ticket = panel.pick(ray(0.), &[])?;
    let mut invalid = step.clone();
    invalid.contacts[0].radius = f32::NAN;
    assert!(panel.step_cloth(invalid).is_err());
    panel.step_cloth(step.clone())?;
    assert!(panel.step_cloth(step).is_err());
    let solved = shot(&mut renderer)?;
    let Poll::Ready(Ok(Some(hit))) = ticket.poll() else {
        return Err("Missing cloth pick".into());
    };
    assert!(hit.distance < 3.6, "{hit:?}");
    assert!(solved.rgba != start.rgba);
    assert!(shot(&mut renderer)?.rgba == solved.rgba);
    assert_eq!(panel.statistics().cloth_steps, 1);
    assert_eq!(panel.statistics().native_shadow_casters, 1);
    assert!(renderer.world_memory_usage().reserved_bytes > base);
    panel.release_gpu();
    assert_eq!(renderer.world_memory_usage().reserved_bytes, base);
    assert!(shot(&mut renderer)?.rgba == start.rgba);
    Ok(())
}

#[test]
fn packed_voxel_rows_match_single_actor_dispatch_for_an_odd_tail() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    let reference = scene_fixture("voxel_rows/reference", 63, false, [255; 4])?;
    let packed = scene_fixture("voxel_rows/packed", 64, false, [255; 4])?;
    let frame = Frame {
        actors: (0..13)
            .map(|i| Actor {
                position: [(i % 4) as f32 - 1.5, (i / 4) as f32 - 1., 1.25],
                radius: 2.,
                scale: 0.35,
                ..Default::default()
            })
            .collect(),
        ambient: [0.4; 3],
        lights: vec![PointLight {
            position: [0., 2., 2.],
            power: [4.; 3],
            radius: 9.,
        }],
        indirect_gain: 0.8,
        ..Default::default()
    };
    for gpu in [&reference, &packed] {
        gpu.submit(frame.clone())?;
    }
    let mut shot = |gpu: &GpuWorld| {
        app.set_extensions(vec![gpu.name().into()]);
        renderer.snapshot(&app.render_shared(), 192, 160, 1., &Interaction::default())
    };
    let expected = shot(&reference)?;
    let actual = shot(&packed)?;
    assert!(actual.rgba == expected.rgba);
    assert_eq!(reference.statistics().packed_voxel_updates, 0);
    assert_eq!(packed.statistics().packed_voxel_updates, 1);
    assert_eq!(
        packed.statistics().occupied_voxels,
        reference.statistics().occupied_voxels
    );
    assert!(packed.statistics().last_error.is_none());
    Ok(())
}

#[test]
fn angular_bounds_match_uncached_pixel_rays_across_motion_and_light_changes() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut city = city_load::City::new("regression/angular")?;
    let mut app = city_ui::CityProbe::new();
    app.set_extensions(city.names());
    app.set_cast(false);
    let draw = |renderer: &mut Renderer, app: &mut city_ui::CityProbe| {
        renderer.snapshot(&app.render_shared(), 640, 360, 1., &Interaction::default())
    };
    for (i, g) in city.groups.iter().enumerate() {
        let before = g.gpu.reservation();
        assert!(g.gpu.set_shadow_bins(3).is_err());
        assert!(g.gpu.set_shadow_bins(17).is_err());
        let side = [4, 7, 12, 16, 6, 9][i];
        g.gpu.set_shadow_bins(side)?;
        assert!(g.gpu.set_light_group(None).is_err());
        assert!(g.gpu.set_probe_shadows(true).is_err());
        assert_eq!(
            g.gpu.reservation().buffer_bytes - before.buffer_bytes,
            16 * 128 * 6 * u64::from(side).pow(2)
        );
    }
    for (n, t, r) in [
        (8, 0.1, 0.),
        (9, 0.2, 0.),
        (45, 1.3, 0.2),
        (128, 1.8, 0.15),
        (128, 3.45, 0.8),
        (128, 8.4, 0.),
    ] {
        let (x, pan) = city.update_lit(t, n)?;
        app.set_track(x);
        app.set_pan(pan);
        for g in &city.groups {
            g.gpu.set_light_grid(false)?;
            g.gpu.set_surface_response(SurfaceResponse {
                light_radius: r,
                ..Default::default()
            })?;
        }
        let raw = draw(&mut renderer, &mut app)?.rgba;
        for g in &city.groups {
            g.gpu.set_light_grid(true)?;
        }
        let bounded = draw(&mut renderer, &mut app)?.rgba;
        assert_eq!(raw.len(), bounded.len());
        let count = raw.iter().zip(&bounded).filter(|(a, b)| a != b).count();
        assert_eq!(
            count, 0,
            "different channel values at t={t}, {n} lights and radius {r}"
        );
        for g in &city.groups {
            assert!(g.gpu.statistics().last_error.is_none());
            assert_eq!(g.gpu.statistics().shadow_grid_updates, 0);
            assert!(g.gpu.set_shadow_bins(0).is_err());
            if n > 8 {
                assert!(g.gpu.statistics().shadow_bound_updates > 0);
            }
        }
    }
    let first = &city.groups[0].gpu;
    let initial = first.statistics().shadow_bound_updates;
    let mut lights = city_load::lights(8.4);
    lights[0].power[2] += 1.;
    first.set_lights(&lights)?;
    draw(&mut renderer, &mut app)?;
    assert_eq!(first.statistics().shadow_bound_updates, initial);
    lights[0].position[0] += 0.5;
    first.set_lights(&lights)?;
    draw(&mut renderer, &mut app)?;
    assert_eq!(first.statistics().shadow_bound_updates, initial + 1);
    first.set_surface_response(SurfaceResponse {
        light_radius: 0.29,
        ..Default::default()
    })?;
    draw(&mut renderer, &mut app)?;
    assert_eq!(first.statistics().shadow_bound_updates, initial + 2);
    Ok(())
}

#[test]
fn shadow_indices_keep_wind_skinning_and_material_seams_pixel_exact() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut normal = city_load::City::new("regression/shadow-color")?;
    let mut indexed = city_load::City::new("regression/shadow-depth")?;
    let mut a = city_ui::CityProbe::new();
    let mut b = city_ui::CityProbe::new();
    a.set_extensions(normal.names());
    b.set_extensions(indexed.names());
    for ui in [&mut a, &mut b] {
        ui.set_cast(true);
        ui.set_atlas(512);
    }
    for g in &normal.groups {
        g.gpu.set_shadow_vertex_reuse(false)?;
    }
    for t in [0.2, 1.3, 2.7] {
        for (city, ui) in [(&mut normal, &mut a), (&mut indexed, &mut b)] {
            let (x, pan) = city.update(t)?;
            ui.set_track(x);
            ui.set_pan(pan);
            for g in &city.groups {
                city_load::Effects::ALL.apply(&g.gpu, Some(g.kind), t)?;
            }
        }
        let draw = |renderer: &mut Renderer, ui: &mut city_ui::CityProbe| {
            renderer.snapshot(&ui.render_shared(), 768, 432, 1., &Interaction::default())
        };
        assert!(
            draw(&mut renderer, &mut a)?.rgba == draw(&mut renderer, &mut b)?.rgba,
            "shadow indexing changed pixels at {t}"
        );
    }
    let mut sizes = vec![];
    for (a, b) in normal.groups.iter().zip(&indexed.groups) {
        let x = a.gpu.statistics();
        let y = b.gpu.statistics();
        assert!(y.last_error.is_none(), "{:?}", y.last_error);
        assert!(b.gpu.set_shadow_vertex_reuse(false).is_err());
        assert_eq!(x.shadow_index_bytes, 0);
        assert_eq!(x.indexed_vertices, y.indexed_vertices);
        assert_eq!(x.native_shadow_casters, y.native_shadow_casters);
        let reserve = b.gpu.reservation().buffer_bytes - a.gpu.reservation().buffer_bytes;
        assert!(reserve >= y.shadow_index_bytes);
        if y.shadow_index_bytes > 0 {
            let n = b.triangles.iter().sum::<usize>() as u64 * 3;
            let width = if n <= 65536 { 2 } else { 4 };
            assert_eq!(y.shadow_index_bytes, (n * width).next_multiple_of(4));
            sizes.push(width);
        }
    }
    assert!(!sizes.is_empty());
    Ok(())
}

#[test]
fn shared_angular_sweeps_preserve_each_actor_owner_and_reject_incompatible_inputs() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut city = city_load::City::new("regression/linked-beams")?;
    let mut app = city_ui::CityProbe::new();
    app.set_extensions(city.names());
    app.set_cast(false);
    for g in &city.groups {
        g.gpu.set_shadow_bins(10)?;
    }
    let draw = |r: &mut Renderer, ui: &mut city_ui::CityProbe| {
        r.snapshot(&ui.render_shared(), 512, 288, 1., &Interaction::default())
    };
    for case in 0..5 {
        let time = 0.42 + case as f32 * 0.79;
        let (x, pan) = city.update_lit(time, 32)?;
        app.set_track(x);
        app.set_pan(pan);
        let lights = city_load::lights(time);
        for (i, g) in city.groups.iter().enumerate() {
            let mut lamps = lights[..32].to_vec();
            lamps[0].power[0] += i as f32;
            let mut radius = 0.2;
            match case {
                1 if i >= 3 => radius = 0.,
                2 if i == 1 => lamps[0].position[0] += 1.,
                2 if i == 2 => lamps[0].radius += 1.,
                3 => lamps.truncate(32 - i),
                _ => {}
            }
            g.gpu.set_light_reuse(!(case == 2 && i == 3))?;
            g.gpu
                .focus_lighting((case == 4 && i == 0).then_some([92., 0., 30.]))?;
            g.gpu.set_lights(&lamps)?;
            g.gpu.set_surface_response(SurfaceResponse {
                light_radius: radius,
                ..Default::default()
            })?;
            g.gpu.set_light_grid(false)?;
        }
        let reference = draw(&mut renderer, &mut app)?.rgba;
        let before = city
            .groups
            .iter()
            .map(|g| g.gpu.statistics())
            .collect::<Vec<_>>();
        for g in &city.groups {
            g.gpu.set_light_grid(true)?;
        }
        let result = draw(&mut renderer, &mut app)?.rgba;
        assert_eq!(
            result
                .iter()
                .zip(&reference)
                .filter(|(a, b)| a != b)
                .count(),
            0,
            "pixel difference for linked case {case}"
        );
        let mut reused = 0;
        for (i, (g, previous)) in city.groups.iter().zip(&before).enumerate() {
            let current = g.gpu.statistics();
            assert!(current.last_error.is_none(), "{:?}", current.last_error);
            assert_eq!(
                current.shadow_bound_updates,
                previous.shadow_bound_updates + 1
            );
            let shared = current.shared_shadow_bounds - previous.shared_shadow_bounds;
            assert!(shared <= 1);
            if case == 2 && (1..=3).contains(&i) {
                assert_eq!(shared, 0);
            }
            reused += shared;
        }
        match case {
            0 | 1 => assert_eq!(reused, 4, "linked case {case}"),
            2 => assert_eq!(reused, 2),
            3 => assert_eq!(reused, 0),
            4 => assert_eq!(reused, 3),
            _ => unreachable!(),
        }
    }
    Ok(())
}

#[test]
fn cached_motion_matches_reprojection_and_invalidates_across_entities() -> TestResult {
    let mut app = GameApp::new(DT)?;
    let mut render = xrack::engine::RenderWorld::default();
    register(&mut render, "engine/resampled", 3)?;
    let a = app.world.spawn((
        LocalTransform::at(0., 0., 0.),
        model(),
        RenderStyle::default(),
    ));
    let b = app.world.spawn((
        LocalTransform::at(4., 0., 0.),
        model(),
        RenderStyle::default(),
    ));
    let limits = MemoryLimits::default();
    app.propagate();
    render.extract(&app.world, app.time(), 0., limits)?;
    app.world
        .get_mut::<LocalTransform>(a)
        .unwrap()
        .set_position(1., 2., 3.);
    app.world.get_mut::<LocalTransform>(b).unwrap().0 = Transform3D::from_trs(
        Point3D::new(5., 0., 0.),
        xrack::runtime::Quaternion3D::from_euler(Vector3D::new(0., 90., 0.)),
        Vector3D::new(1., 1., 1.),
    );
    app.step()?;
    render.extract(&app.world, app.time(), 0.1, limits)?;
    let mut reference = xrack::engine::RenderWorld::default();
    register(&mut reference, "engine/reference", 3)?;
    for alpha in [0.25, 0.4, 0.55, 0.9] {
        let stats = render.extract(&app.world, app.time(), alpha, limits)?;
        assert_eq!(stats.translated, 1);
        assert_eq!(stats.inspected, 2);
        let same = render.extract(&app.world, app.time(), alpha, limits)?;
        assert_eq!((same.inspected, same.updated), (0, 0));
        reference.invalidate();
        reference.extract(&app.world, app.time(), alpha, limits)?;
        for entity in [a, b] {
            assert_eq!(
                render.projected_actor(entity).unwrap().position,
                reference.projected_actor(entity).unwrap().position
            );
            assert_eq!(
                render.projected_actor(entity).unwrap().orientation,
                reference.projected_actor(entity).unwrap().orientation
            );
        }
        assert_eq!(app.world.get::<LocalTransform>(a).unwrap().0.origin().x, 1.);
    }
    app.world
        .get_mut::<LocalTransform>(a)
        .unwrap()
        .set_position(3., 4., 5.);
    app.step()?;
    let forward = render.extract(&app.world, app.time(), 0.25, limits)?;
    assert_eq!(forward.translated, 1);
    assert_eq!(render.projected_actor(a).unwrap().position, [1.5, 2.5, 3.5]);
    // The previous rotational track stopped and may now leave the active set.
    assert_eq!(
        render
            .extract(&app.world, app.time(), 0.5, limits)?
            .inspected,
        1
    );
    render.extract(&app.world, app.time(), 1., limits)?;
    assert_eq!(render.projected_actor(a).unwrap().position, [3., 4., 5.]);
    render.extract(&app.world, app.time(), 0.5, limits)?;
    assert_eq!(render.projected_actor(a).unwrap().position, [2., 3., 4.]);
    render.extract(&app.world, app.time(), 0.7, limits)?;
    // A skipped tick changed the basis, even though the latest interval
    // contains only a translation. A new mover must join the projection too.
    app.world.get_mut::<LocalTransform>(a).unwrap().0 = Transform3D::from_trs(
        Point3D::new(3., 4., 5.),
        xrack::runtime::Quaternion3D::from_euler(Vector3D::new(0., 45., 0.)),
        Vector3D::new(1., 1., 1.),
    );
    app.step()?;
    app.world
        .get_mut::<LocalTransform>(a)
        .unwrap()
        .set_position(4., 4., 5.);
    app.step()?;
    let jumped = render.extract(&app.world, app.time(), 0.25, limits)?;
    assert_eq!(jumped.translated, 0);
    reference.invalidate();
    reference.extract(&app.world, app.time(), 0.25, limits)?;
    assert_eq!(render.projected_actor(a), reference.projected_actor(a));
    app.world
        .get_mut::<LocalTransform>(b)
        .unwrap()
        .set_position(7., 0., 0.);
    app.step()?;
    render.extract(&app.world, app.time(), 0.5, limits)?;
    assert_eq!(render.projected_actor(b).unwrap().position, [6., 0., 0.]);
    assert_eq!(render.projected_actor(a).unwrap().position, [4., 4., 5.]);
    app.world.get_mut::<RenderStyle>(a).unwrap().tint = [1., 0.3, 0.5];
    let refreshed = render.extract(&app.world, app.time(), 0.94, limits)?;
    assert_eq!(refreshed.translated, 0);
    assert_eq!(render.projected_actor(a).unwrap().tint, [1., 0.3, 0.5]);
    app.world.despawn(a);
    let fresh = app.world.spawn((LocalTransform::at(-20., 0., 0.), model()));
    app.propagate();
    let reset = render.extract(&app.world, app.time(), 0.99, limits)?;
    assert!(reset.reconciled && render.projected_actor(a).is_none());
    assert_eq!(
        render.projected_actor(fresh).unwrap().position,
        [-20., 0., 0.]
    );
    Ok(())
}

#[test]
fn virtual_texture_feedback_publishes_the_most_visible_ready_tile_first() -> TestResult {
    use std::{cell::RefCell, rc::Rc};
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let bytes = 8 * 8 * 4;
    renderer.set_world_texture_limits(TextureLimits {
        atlas_bytes: bytes * 6,
        upload_bytes_per_frame: bytes,
    })?;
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
        uv: [(x + 1.) * 0.32, (y + 1.) * 0.32],
        bones: [0; 8],
        weights: [1., 0., 0., 0., 0., 0., 0., 0.],
    })
    .to_vec();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let calls = seen.clone();
    let world = GpuWorld::register_stream(
        "engine/texture-priority",
        Batch {
            capacity: 1,
            vertices,
            skin: Skin::Baked {
                joints: 1,
                palette: vec![Joint::default()],
            },
            texture: VirtualTexture {
                edge: 8,
                side: 2,
                slots: 5,
                uploads_per_frame: 4,
                root: vec![16; bytes as usize],
            },
            volume: Volume {
                origin: [-4.; 3],
                spacing: 1.,
                size: [9; 3],
                bounces: 1,
                reflectance: 0.5,
            },
        },
        move |tile| {
            calls.borrow_mut().push(tile);
            Ok(Some(vec![255; bytes as usize]))
        },
    )?;
    let mut app = SceneExtensionProbe::new();
    app.set_extensions(vec![world.name().into()]);
    world.submit(Frame {
        actors: vec![Actor::default()],
        ..Default::default()
    })?;
    let mut previous = 0;
    for i in 1..=24 {
        app.set_extension_revision(i);
        renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default())?;
        let stats = world.statistics();
        assert!(stats.uploads <= previous + 1);
        previous = stats.uploads;
        if previous == 4 {
            break;
        }
    }
    assert_eq!(
        seen.borrow().first().copied(),
        Some(Tile { mip: 0, x: 0, y: 0 })
    );
    assert_eq!(previous, 4);
    let stats = world.statistics();
    assert_eq!((stats.tile_replans, stats.pending_tiles), (0, 0));
    assert!(stats.uploaded_taps > 0 && stats.upload_deferrals > 0);
    Ok(())
}

#[test]
fn moving_shards_match_full_projection_across_turns_teleports_and_rebinding() -> TestResult {
    projection_fixtures::moving_shards(|world, app, alpha, limits, _| {
        world.extract(&app.world, app.time(), alpha, limits)
    })?;
    Ok(())
}

#[test]
fn linked_occupancy_matches_ordered_gpu_merge_across_device_sized_chunks() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_actor(false);
    // The large group needs more bindings than the specialized kernel may
    // request, even on a desktop adapter with generous WebGPU limits.
    for count in [2usize, 7, 17] {
        let make = |prefix: &str, share: bool| -> TestResult<Vec<GpuWorld>> {
            (0..count)
                .map(|i| -> TestResult<_> {
                    let gpu = scene_fixture(
                        &format!("engine/{prefix}-{count}-{i:02}"),
                        4,
                        false,
                        [255; 4],
                    )?;
                    gpu.set_light_group(Some(prefix))?;
                    gpu.set_light_reuse(share)?;
                    Ok(gpu)
                })
                .collect()
        };
        let reference = make("ordered-grid", false)?;
        let optimized = make("packed-grid", true)?;
        let mut draw = |worlds: &[GpuWorld], step: i64| -> TestResult<_> {
            let before = worlds[0].statistics().light_merge_dispatches;
            for (i, world) in worlds.iter().enumerate() {
                let actor = if i == 0 {
                    Actor {
                        radius: 1.5,
                        ..Default::default()
                    }
                } else {
                    Actor {
                        position: [
                            ((i as i64 + step) % 4) as f32 * 0.55 - 0.85,
                            (i % 3) as f32 * 0.45 - 0.4,
                            0.9 + (i / 8) as f32 * 0.36,
                        ],
                        scale: 0.19,
                        radius: 1.5,
                        ..Default::default()
                    }
                };
                let emission = if step == 2 && i == count - 1 {
                    [24., 2., 1.]
                } else {
                    [0.; 3]
                };
                world.submit_scene(
                    Frame {
                        actors: vec![actor],
                        lights: vec![PointLight {
                            position: [-0.8, 1., 3.],
                            radius: 5.,
                            power: [10., 16., 22.],
                        }],
                        ambient: [0.05; 3],
                        indirect_gain: 1.,
                        ..Default::default()
                    },
                    vec![Instance {
                        emission,
                        ..Default::default()
                    }],
                )?;
            }
            app.set_extensions(worlds.iter().map(|w| w.name().to_owned()).collect());
            let image =
                renderer.snapshot(&app.render_shared(), 112, 96, 1., &Interaction::default())?;
            for world in worlds {
                let stats = world.statistics();
                assert_eq!(stats.light_peers, count - 1);
                assert!(stats.last_error.is_none(), "{:?}", stats.last_error);
            }
            Ok((
                image.rgba,
                worlds[0].statistics().light_merge_dispatches - before,
            ))
        };
        let mut last = None;
        for step in 0..4 {
            let (actual, calls) = draw(&optimized, step)?;
            let (expected, baseline) = draw(&reference, step)?;
            assert!(
                actual == expected,
                "occupancy differs at {count} participants, step {step}"
            );
            assert_eq!(baseline, count as u64 * 2);
            if step == 2 {
                assert_eq!(calls, baseline, "emitter overlap must retain order");
            } else {
                assert!(calls > 0 && calls < baseline, "count={count} calls={calls}");
            }
            if let Some(previous) = last {
                assert!(
                    previous != actual,
                    "a moving occluder must affect the image"
                );
            }
            last = Some(actual);
        }
    }
    Ok(())
}

#[test]
fn optional_component_removals_patch_only_the_affected_actor() -> TestResult {
    let mut app = GameApp::new(DT)?;
    let mut render = xrack::engine::RenderWorld::default();
    register(&mut render, "engine/delta", 64)?;
    let ids: Vec<_> = (0..48)
        .map(|_| {
            app.world.spawn((
                model(),
                RenderStyle {
                    tint: [0.2, 0.4, 0.8],
                    ..Default::default()
                },
                xrack::game::AnimationState::new("walk"),
            ))
        })
        .collect();
    render.extract(&app.world, app.time(), 1., MemoryLimits::default())?;
    let slot = render.slot(ids[6]);
    assert_eq!(
        render.projected_actor(ids[5]).unwrap().tint,
        [0.2, 0.4, 0.8]
    );
    app.world.remove::<RenderStyle>(ids[5]);
    app.world.remove::<xrack::game::AnimationState>(ids[5]);
    let diff = render.extract(&app.world, app.time(), 1., MemoryLimits::default())?;
    assert!(!diff.reconciled);
    assert_eq!(diff.inspected, 1);
    assert_eq!(diff.updated, 1);
    assert_eq!(render.projected_actor(ids[5]).unwrap().tint, [1.; 3]);
    assert_eq!(render.slot(ids[6]), slot);
    let before = render.projected_actor(ids[5]).unwrap().position;
    render.invalidate();
    render.extract(&app.world, app.time(), 1., MemoryLimits::default())?;
    assert_eq!(render.projected_actor(ids[5]).unwrap().position, before);
    assert_eq!(render.projected_actor(ids[5]).unwrap().tint, [1.; 3]);
    Ok(())
}

#[test]
fn renderer_emits_gpu_release_only_when_its_last_owner_retires() -> TestResult {
    use xrack::assets::{AssetDatabase, AssetEvent, AssetServer};
    let mut db = AssetDatabase::default();
    db.register("box", "box".into(), Default::default())?;
    let mut assets = AssetServer::new(db, 1024, 1);
    let key = assets.key("box").unwrap();
    let graph = assets.load_graph(&key, |_, _| Ok(((), 4)))?;
    let token = assets.gpu_lease(graph.handle()).unwrap();
    let mut reader = assets.subscribe();
    let mut view = xrack::engine::RenderWorld::default();
    register(&mut view, "release/lease", 2)?;
    view.keep_resident(7, token.clone())?;
    let mut app = GameApp::new(DT)?;
    let id = app.world.spawn((model(),));
    view.extract(&app.world, app.time(), 1., MemoryLimits::default())?;
    assert!(view.unregister(7).is_err());
    assert!(reader.next().is_none());
    app.world.despawn(id);
    view.extract(&app.world, app.time(), 1., MemoryLimits::default())?;
    view.unregister(7)?;
    assert!(reader.next().is_none());
    drop(token);
    assert!(matches!(reader.next(),Some(AssetEvent::GpuReleased(h)) if h.key()=="box"));
    assert!(reader.next().is_none());
    Ok(())
}

#[test]
fn resident_intervals_seek_patch_and_share_caster_and_pick_transforms() -> TestResult {
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))?;
    let mut app = SceneExtensionProbe::new();
    app.set_world_shadows(true);
    let segment = RootSegment {
        offsets: [[-0.75, 0., 0.], [0.75, 0., 0.]],
        rotations: [[0., 0., 0., 1.], [0., 0., 0., -1.]],
        ..Default::default()
    };
    let mut tracks = vec![RootSegment::default(); 130];
    tracks[65] = segment;
    let world =
        projection_fixtures::configured_fixture("resident/segments", 130, false, [255; 4], false)?
            .with_root_segments(tracks)?;
    world.set_native_shadows(true)?;
    let mut actors = vec![
        Actor {
            position: [6., 0., 0.],
            scale: 0.1,
            radius: 1.6,
            ..Default::default()
        };
        130
    ];
    actors[65] = Actor {
        position: [0., 0., 1.25],
        scale: 0.23,
        radius: 1.6,
        ..Default::default()
    };
    let mut bindings = vec![
        Instance {
            voxelize: false,
            ..Default::default()
        };
        130
    ];
    bindings[65].voxelize = true;
    world.submit_scene(
        Frame {
            actors,
            ambient: [1.; 3],
            ..Default::default()
        },
        bindings,
    )?;
    app.set_extensions(vec![world.name().into()]);
    let mut draw = || renderer.snapshot(&app.render_shared(), 96, 80, 1., &Interaction::default());
    let left = draw()?.rgba;
    let initial = world.statistics();
    assert_eq!(initial.native_shadow_casters, 1);
    assert_eq!(initial.caster_rows_scanned, 130);
    for (t, x) in [(0.5, 0.), (1., 0.75), (0., -0.75)] {
        world.set_time(t)?;
        let hit = world.pick(ray(x), &[])?;
        let frame = draw()?;
        assert!(matches!(hit.poll(), Poll::Ready(Ok(Some(_)))));
        assert_eq!(left == frame.rgba, t == 0.);
        let current = world.statistics();
        assert_eq!(current.actor_bytes, initial.actor_bytes);
        assert_eq!(current.motion_bytes, initial.motion_bytes);
        assert_eq!(current.caster_rows_scanned, initial.caster_rows_scanned);
    }
    let shifted = RootSegment {
        offsets: [[0.75, 0., 0.]; 2],
        ..segment
    };
    assert!(
        world
            .update_root_segments(&[(65, shifted), (130, shifted)])
            .is_err()
    );
    assert_eq!(world.update_root_segments(&[(65, shifted)])?, 1);
    assert_eq!(world.update_root_segments(&[(65, shifted)])?, 0);
    assert!(draw()?.rgba != left);
    let after = world.statistics();
    assert_eq!(after.actor_bytes, initial.actor_bytes);
    assert_eq!(after.motion_bytes - initial.motion_bytes, 64);
    assert_eq!(after.caster_rows_scanned - initial.caster_rows_scanned, 64);
    assert_eq!(after.caster_list_uploads, initial.caster_list_uploads);
    Ok(())
}
