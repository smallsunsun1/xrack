//! Shared correctness workloads for game extraction and native projection.
use custom_render_ui::SceneExtensionProbe;
use std::time::Duration;
use xrack::{
    Component,
    ecs::Entity,
    engine::{Extraction, GameRuntime, MemoryLimits, Model, RenderStyle, RenderWorld},
    game::{GameApp, transform::LocalTransform},
    layout::Interaction,
    renderer::{Renderer, gpu_world::*},
    runtime::scene3d::Transform3D,
    scene3d::{Point3D, Vector3D},
};

pub type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
pub const DT: Duration = Duration::from_millis(20);

pub fn fixture(key: &str, capacity: u32) -> Result<GpuWorld, String> {
    scene_fixture(key, capacity, true, [255; 4])
}
pub fn scene_fixture(
    key: &str,
    capacity: u32,
    meshlets: bool,
    texel: [u8; 4],
) -> Result<GpuWorld, String> {
    configured_fixture(key, capacity, meshlets, texel, true)
}

pub fn configured_fixture(
    key: &str,
    capacity: u32,
    meshlets: bool,
    texel: [u8; 4],
    voxelize: bool,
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
            voxelize,
            ..Default::default()
        },
        |_| Ok(None),
    )
}
pub fn model() -> Model {
    Model {
        prefab: 7,
        transform: Transform3D::IDENTITY,
    }
}
pub fn register(
    runtime: &mut xrack::engine::RenderWorld,
    prefix: &'static str,
    capacity: u32,
) -> Result<(), String> {
    runtime.register(7, move |index| {
        fixture(&format!("{prefix}/{index}"), capacity)
    })
}

pub struct Projection {
    pub runtime: GameRuntime,
    pub ids: Vec<Entity>,
    pub renderer: Renderer,
    pub app: SceneExtensionProbe,
}

/// Seed a sparse world, verify the edit path, then fill the camera densely.
pub fn dense_projection() -> TestResult<Projection> {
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
    assert_eq!(
        runtime
            .render
            .slot(ids[88000])
            .ok_or("missing projection entity")?
            .batch,
        3
    );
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
        .ok_or("missing projection entity")?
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
        runtime
            .app
            .world
            .get_mut::<Model>(id)
            .ok_or("missing projection entity")?
            .transform = Transform3D::from_trs(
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
    Ok(Projection {
        runtime,
        ids,
        renderer,
        app,
    })
}

pub fn moving_shards(
    mut extract: impl FnMut(
        &mut RenderWorld,
        &GameApp,
        f64,
        MemoryLimits,
        bool,
    ) -> Result<Extraction, String>,
) -> TestResult<(usize, usize)> {
    use xrack::{engine::RenderWorld, game::transform::GlobalTransform, runtime::Quaternion3D};
    const COUNT: usize = 4096;
    let mut app = GameApp::new(DT)?;
    let mut fast = RenderWorld::default();
    let mut reference = RenderWorld::default();
    register(&mut fast, "engine/moving-groups", 1024)?;
    register(&mut reference, "engine/checked-groups", 1024)?;
    let actors = (0..COUNT)
        .map(|i| {
            let mut mesh = model();
            if i % 31 == 0 {
                mesh.transform = LocalTransform::at(-0.3, 0.1, 0.15).0;
            }
            app.world.spawn((
                LocalTransform::at(i as f64, 0., 0.),
                mesh,
                RenderStyle::default(),
            ))
        })
        .collect::<Vec<_>>();
    let limits = MemoryLimits::default();
    let mut reused = 0;
    let mut projected = 0;
    app.propagate();
    fast.extract(&app.world, app.time(), 0., limits)?;
    for step in 1..=8 {
        for (i, &id) in actors.iter().enumerate() {
            let z = if step < 6 {
                step as f64 * 0.07
            } else {
                step as f64 * 0.07 + 100.
            };
            let local = app
                .world
                .get_mut::<LocalTransform>(id)
                .ok_or("missing projection entity")?;
            local.set_position(i as f64, 0., z);
            if step == 4 && i % 17 == 0 {
                local.0 = Transform3D::from_trs(
                    Point3D::new(i as f64, 0., z),
                    Quaternion3D::from_euler(Vector3D::new(0., 30., 0.)),
                    Vector3D::new(1., 1., 1.),
                );
            }
            if step == 6 && i % 19 == 0 {
                let pose = local.0;
                *app.world
                    .get_mut::<GlobalTransform>(id)
                    .ok_or("missing projection entity")? = GlobalTransform::stationary(pose);
            }
        }
        if step == 7 {
            app.world
                .get_mut::<Model>(actors[7])
                .ok_or("missing projection entity")?
                .transform = LocalTransform::at(0.25, 0., 0.).0;
            app.world
                .get_mut::<RenderStyle>(actors[2200])
                .ok_or("missing projection entity")?
                .tint = [0.7, 0.85, 1.];
        }
        app.step()?;
        for alpha in [0.125, 0.5, 0.875] {
            let measured = extract(&mut fast, &app, alpha, limits, false)?;
            reused += measured.translated;
            projected += measured.inspected;
            reference.invalidate();
            extract(&mut reference, &app, alpha, limits, true)?;
            assert_eq!(measured.batches, 4);
            assert_eq!(measured.visible, COUNT);
            for &id in &actors {
                assert_eq!(fast.slot(id), reference.slot(id));
                assert_eq!(
                    fast.projected_actor(id),
                    reference.projected_actor(id),
                    "step={step}, alpha={alpha}, actor={id:?}"
                );
            }
        }
    }
    assert!(reused >= COUNT * 18, "reused={reused}");
    Ok((projected, reused))
}
