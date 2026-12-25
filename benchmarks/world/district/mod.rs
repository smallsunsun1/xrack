//! Dense, disjoint urban districts. Each cut replaces the entire local
//! simulation. GPU registrations stay resident across cuts.
use city_load::{Kind, POPULATION};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};
use xrack::{
    Quaternion3D,
    ecs::World,
    engine::{
        Authored, Clip, Model, PreparedProjection, RenderSchema, RenderStyle, RenderWorld,
        StaticPlacement,
    },
    game::{
        GameApp,
        content::{Object, Snapshot},
        partition::{Cell, PersistentId, WorldPosition},
        physics::{Body, BodyMode, Shape, Tires, Vehicle},
        transform::LocalTransform,
    },
    renderer::gpu_world::Frame,
    scene3d::{Point3D, Transform3D, Vector3D},
};
pub mod buildings;
pub mod grid;
mod motion;
pub mod route;
use motion::Drivers;
pub use motion::Simulation;
pub const DISTRICTS: u32 = 10;
pub const STEP: Duration = Duration::from_millis(50);
pub(crate) const GROUPS: [Kind; 7] = [
    Kind::Near,
    Kind::Crowd,
    Kind::Tower,
    Kind::Tree,
    Kind::Bed(0),
    Kind::Bed(1),
    Kind::Car,
];

fn origin(index: u32) -> Cell {
    [i64::from(index) * 14 - 63, 0]
}

/// Configure each new shard before RenderWorld inspects its reservation.
/// Streamed replacements must be provisioned exactly like the first frame.
#[derive(Default, Clone, Copy)]
pub struct ShadowSettings {
    pub bins: Option<u8>,
    pub cached: bool,
    pub color_indices: bool,
}
pub fn register(
    render: &mut RenderWorld,
    prefix: &str,
    travel: bool,
    stress: bool,
    shadows: ShadowSettings,
) -> Result<(), String> {
    for (i, kind) in GROUPS.into_iter().enumerate() {
        let key = i as u32 + 1;
        let label = prefix.to_owned();
        render.register(key, move |index| {
            let name = format!("{label}/{index}");
            let gpu = if stress && key == 2 {
                kind.register_capacity(&name, 1012 + route::EXTRA as u32)
            } else if travel && (3..=6).contains(&key) {
                kind.register_capacity(&name, route::COUNTS[i - 2] * route::LIVE)
            } else {
                kind.register(&name)
            }?;
            if shadows.color_indices {
                gpu.set_shadow_vertex_reuse(false)?;
            }
            if let Some(side) = shadows.bins {
                gpu.set_shadow_bins(side)?;
            }
            if shadows.cached && matches!(key, 1 | 2 | 7) {
                gpu.set_surface_response(xrack::renderer::gpu_world::SurfaceResponse {
                    light_radius: if key == 7 { 0.15 } else { 0.2 },
                    ..Default::default()
                })?;
                gpu.set_probe_shadows(true)?;
            }
            Ok(gpu)
        })?;
        render.set_lighting(
            key,
            Frame {
                lights: city_load::lights(0.),
                ambient: [0.43, 0.52, 0.68],
                indirect_gain: 0.48,
                ..Default::default()
            },
        )?;
    }
    Ok(())
}

pub fn bake(path: &Path, count: u32) -> std::io::Result<Snapshot> {
    let base = Snapshot::open(path)?;
    if base.revision().is_some() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "use a fresh benchmark directory",
        ));
    }
    let mut edit = base.edit();
    let frames = GROUPS.map(Kind::seed);
    for district in 0..count {
        let mut groups: BTreeMap<Cell, Vec<Object>> = BTreeMap::new();
        let mut object = 0;
        for (n, frame) in frames.iter().enumerate() {
            // Replace 500 plants by vehicles. Keep the original offscreen
            // fixture and the target population of each district unchanged.
            let take = frame.actors.len() - if n == 5 { frames[6].actors.len() } else { 0 };
            for (i, actor) in frame.actors.iter().take(take).enumerate() {
                let [mut x, mut y, mut z] = actor.position.map(f64::from);
                if (3..=5).contains(&n) {
                    x += x.signum() * 12.;
                }
                if n == 6 {
                    y = 0.65;
                }
                // Districts share the street layout, but differ in planting,
                // street direction, facade heights and palette.
                if district % 2 == 1 {
                    x = -x;
                }
                if (2..6).contains(&n) {
                    z -= f64::from(district) * 0.35;
                }
                let p = WorldPosition::new(origin(district), [x, y, z])?;
                object += 1;
                let mut row = Object::new(
                    PersistentId::authored(district + 1, object),
                    n as u32 + 1,
                    p.local,
                );
                row.scale = f64::from(actor.scale);
                if n == 2 {
                    row.scale *= 1. + 0.03 * f64::from(district);
                }
                row.tint = actor.tint.map(|v| (v * 225.).round() as u8);
                row.tint[district as usize % 3] =
                    row.tint[district as usize % 3].saturating_add((district * 4) as u8);
                row.yaw = 2.
                    * f64::from(actor.orientation[1])
                        .atan2(f64::from(actor.orientation[3]))
                        .to_degrees();
                if n == 6 && i / 8 == 12 {
                    row.collision = Some([0.92, 0.31, 2.1]);
                }
                groups.entry(p.cell).or_default().push(row);
            }
        }
        for (cell, rows) in groups {
            edit.set(cell, rows)?;
        }
    }
    edit.commit()
}

pub struct Ready {
    pub index: u32,
    pub app: GameApp,
    pub projection: PreparedProjection,
    pub drivers: Drivers,
    pub source_bytes: u64,
    pub cells: usize,
    pub read: Duration,
    pub build: Duration,
    pub project: Duration,
}

pub fn pose([x, y, z]: [f64; 3], yaw: f64, s: f64) -> Transform3D {
    Transform3D::from_trs(
        Point3D::new(x, y, z),
        Quaternion3D::from_axis_angle(Vector3D::new(0., 1., 0.), yaw),
        Vector3D::new(s, s, s),
    )
}

pub fn load(snapshot: &Snapshot, index: u32, schema: RenderSchema) -> Result<Ready, String> {
    load_into(snapshot, index, schema, World::new())
}

pub fn load_into(
    snapshot: &Snapshot,
    index: u32,
    schema: RenderSchema,
    world: World,
) -> Result<Ready, String> {
    let started = Instant::now();
    let mut app = GameApp::from_world(STEP, (), world).map_err(|e| e.to_string())?;
    let mut drivers = Drivers::default();
    let mut cells = 0;
    let mut count = 0;
    let mut source_bytes = 0;
    let mut read = Duration::ZERO;
    let radii = GROUPS.map(Kind::radius);
    let center = origin(index);
    for entry in snapshot
        .cells()
        .iter()
        .filter(|e| e.cell[0].abs_diff(center[0]) <= 6)
    {
        let start = Instant::now();
        let rows = snapshot.read(entry.cell).map_err(|e| e.to_string())?;
        read += start.elapsed();
        cells += 1;
        source_bytes += entry.payload.bytes;
        for row in rows {
            if row.id.0 >> 32 != u64::from(index) + 1 {
                return Err("foreign district".into());
            }
            let (placement, movement) = describe(entry.cell, row, center, &radii)?;
            spawn(&mut app.world, &mut drivers, placement, movement);
            count += 1;
        }
    }
    if count != POPULATION || !drivers.complete(1024, 8) {
        return Err("incomplete district".into());
    }
    app.world.spawn((
        LocalTransform::at(0., -0.5, -190.),
        Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(40., 1., 530.))),
    ));
    app.propagate();
    let build = started.elapsed() - read;
    let start = Instant::now();
    let projection = schema.prepare(&app.world, app.time(), app.alpha())?;
    Ok(Ready {
        app,
        drivers,
        index,
        projection,
        cells,
        source_bytes,
        read,
        build,
        project: start.elapsed(),
    })
}

#[derive(Clone, Copy)]
struct Motion {
    sidewalk: f64,
    pos: [f64; 3],
    yaw: f64,
    scale: f64,
    collision: Option<[f64; 3]>,
}
fn describe(
    cell: Cell,
    row: Object,
    center: Cell,
    radii: &[f32; 7],
) -> Result<(StaticPlacement, Option<Motion>), String> {
    if row.asset == 0 {
        return Err("missing asset".into());
    }
    let key = row.asset;
    let radius = *radii.get(key as usize - 1).ok_or("unknown city asset")?;
    let pos = WorldPosition {
        cell,
        local: row.position,
    }
    .relative_to(center);
    let mobile = matches!(key, 1 | 2 | 7);
    let auth = Authored { key: row.id, cell };
    let model = Model {
        prefab: key,
        transform: if mobile {
            pose([0.; 3], 0., row.scale)
        } else {
            pose(pos, row.yaw, row.scale)
        },
    };
    let style = RenderStyle {
        radius,
        layers: row.layers,
        tint: row.tint.map(|v| f32::from(v) / 225.),
        clip: if key <= 2 {
            Clip {
                first: 0,
                samples: 48,
                fps: 29. + (row.id.0 % 14) as f32,
                phase: (row.id.0 % 48) as f32,
            }
        } else {
            Clip::default()
        },
        ..Default::default()
    };

    Ok((
        StaticPlacement {
            source: auth,
            model,
            style,
        },
        mobile.then_some(Motion {
            sidewalk: 0.,
            pos,
            yaw: row.yaw,
            scale: row.scale,
            collision: row.collision,
        }),
    ))
}
fn spawn(world: &mut World, drivers: &mut Drivers, p: StaticPlacement, motion: Option<Motion>) {
    let StaticPlacement {
        source: auth,
        model,
        style,
    } = p;
    let key = model.prefab;
    let Some(Motion {
        sidewalk,
        pos,
        yaw,
        scale,
        collision,
    }) = motion
    else {
        world.spawn((auth, model, style));
        return;
    };
    let local = LocalTransform(pose(pos, yaw, 1.));
    if let Some([x, y, z]) = collision {
        let id = world.spawn((
            auth,
            model,
            style,
            local,
            Body::new(
                BodyMode::Dynamic { mass: 1250. },
                Shape::Box(Vector3D::new(
                    2. * x * scale,
                    2. * y * scale,
                    2. * z * scale,
                )),
            ),
            Vehicle {
                throttle: 0.22,
                ..Default::default()
            },
            Tires::default(),
        ));
        drivers.dynamic.push(id);
    } else {
        let id = world.spawn((auth, model, style, local));
        drivers.add(id, key, yaw, sidewalk);
    }
}
