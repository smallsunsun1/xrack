//! A persistent simulation along a 5.888 km street. Disk cells are grouped
//! by road segment and split into smaller upload pages at load time.
use super::*;
use std::{
    collections::VecDeque,
    sync::{Arc, mpsc},
};
use tokio::runtime::Handle;
use xrack::{
    ecs::Entity,
    engine::{GameRuntime, PreparedPage, RenderSlot, StaticPage},
    game::{
        FixedTime, GameError,
        partition::CELL_METERS,
        physics::{Velocity, WheelState},
        transform::GlobalTransform,
    },
};

pub const SEGMENTS: u32 = 46;
pub const LIVE: u32 = 5;
pub const COUNTS: [u32; 4] = [160, 448, 10549, 10549];
pub const PER_SEGMENT: usize = 21706;
pub const EXTRA: usize = 3072;
pub const ACTIVE: usize = PER_SEGMENT * LIVE as usize + 1524;
const PAGES: usize = 8;
const CAST: u32 = 100;
const START: f64 = 1.5 * CELL_METERS;
const DELAY: f64 = 1.5;
fn bad(err: impl ToString) -> String {
    err.to_string()
}

const FIRST_TILE: u32 = 8;
use xrack::game::terrain::{Surface, Terrain};
pub fn cook(path: &Path, relief: bool) -> std::io::Result<Snapshot> {
    cook_sections(path, SEGMENTS, relief)
}
fn elevation_tile(index: u32) -> std::io::Result<Terrain> {
    Terrain::sample(
        [64, 64],
        200,
        |[x, z]| {
            let bank = ((x.abs() - 36.) / 24.).clamp(0., 1.);
            let border = ((64. - z.abs()) / 24.).clamp(0., 1.);
            let hill = (z * 0.09 + index as f64).cos() * (x * 0.15).sin();
            (bank * bank * border * border * (520. + 330. * hill) - 8.).round() as i16
        },
        |[x, _]| {
            if x.abs() < 24. {
                Surface::Road
            } else {
                Surface::Grass
            }
        },
    )
}
fn tile_pose(segment: u32) -> Transform3D {
    pose([0., 0., -(segment as f64 + 0.5) * CELL_METERS], 0., 1.)
}
fn cook_sections(path: &Path, segments: u32, relief: bool) -> std::io::Result<Snapshot> {
    let base = Snapshot::open(path)?;
    if base.revision().is_some() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "use a fresh benchmark directory",
        ));
    }
    let mut edit = base.edit();
    let frames = GROUPS.map(Kind::seed);
    let mut cast = Vec::new();
    for k in [0, 1, 6] {
        for (i, a) in frames[k].actors.iter().enumerate() {
            let [x, _, z] = a.position.map(f64::from);
            let position = [x, if k == 6 { 0.65 } else { 0. }, z - START];
            let mut row = Object::new(
                PersistentId::authored(CAST, cast.len() as u32 + 1),
                k as u32 + 1,
                position,
            );
            row.scale = a.scale.into();
            row.tint = a.tint.map(|v| (v * 225.).round() as u8);
            row.yaw = 2.
                * f64::from(a.orientation[1])
                    .atan2(f64::from(a.orientation[3]))
                    .to_degrees();
            if k == 6 && i / 8 == 12 {
                row.collision = Some([0.92, 0.31, 2.1]);
            }
            cast.push(row);
        }
    }
    for segment in 0..segments {
        let terrain = if relief {
            let tile = elevation_tile(segment % LIVE)?;
            if segment < LIVE {
                tile.publish(base.cache(), &mut edit, FIRST_TILE + segment)?;
            }
            Some(tile)
        } else {
            None
        };
        let mut groups: BTreeMap<Cell, Vec<Object>> = BTreeMap::new();
        for mut row in cast.iter().cloned() {
            let pos = WorldPosition::new([0, 0], row.position)?;
            if pos.cell[1] == -1 - i64::from(segment) {
                row.position = pos.local;
                groups.entry(pos.cell).or_default().push(row);
            }
        }
        let mut id = 0;
        for (k, &count) in COUNTS.iter().enumerate() {
            let actors = &frames[k + 2].actors;
            for index in 0..count {
                let i = index as usize;
                let a = actors[(i + segment as usize * count as usize) % actors.len()];
                let [x, _, _] = a.position.map(f64::from);
                let x = if k == 0 { x } else { x + x.signum() * 12. };
                // Full-width rows of buildings; stagger trees and planting.
                let fraction = if k == 0 {
                    (f64::from(index / 32) + 0.5) / 5.
                } else {
                    ((u64::from(index) * 7919 + u64::from(segment) * 131) % u64::from(count)) as f64
                        / f64::from(count)
                };
                let z = fraction * CELL_METERS;
                let y = terrain
                    .as_ref()
                    .filter(|_| x.abs() <= CELL_METERS * 0.5)
                    .map_or(0., |tile| {
                        tile.elevation([x, z - CELL_METERS * 0.5]).max(0.)
                    });
                let p = WorldPosition::new([0, -1 - i64::from(segment)], [x, y, z])?;
                id += 1;
                let mut row = Object::new(
                    PersistentId::authored(segment + 1, id),
                    k as u32 + 3,
                    p.local,
                );
                row.scale = f64::from(a.scale);
                row.tint = a.tint.map(|v| (v * 218.).round() as u8);
                row.tint[(segment % 3) as usize] =
                    row.tint[(segment % 3) as usize].saturating_add((segment % 9) as u8 * 3);
                row.yaw = 2.
                    * f64::from(a.orientation[1])
                        .atan2(f64::from(a.orientation[3]))
                        .to_degrees();
                groups.entry(p.cell).or_default().push(row);
            }
        }
        for (cell, rows) in groups {
            edit.set(cell, rows)?;
        }
    }
    edit.commit()
}

type Cast = Vec<(StaticPlacement, Motion)>;
struct Section {
    pages: VecDeque<PreparedPage>,
    cast: Cast,
}
fn read(
    snapshot: &Snapshot,
    segment: u32,
    schema: &RenderSchema,
    initial: bool,
) -> Result<Section, String> {
    let radii = GROUPS.map(Kind::radius);
    let mut pages: [Vec<_>; PAGES] =
        std::array::from_fn(|_| Vec::with_capacity(PER_SEGMENT / PAGES + 1));
    let mut cast = vec![];
    let mut counts = [0; 4];
    let mut seen = vec![false; PER_SEGMENT];
    for e in snapshot
        .cells()
        .iter()
        .filter(|e| e.cell[1] == -1 - i64::from(segment))
    {
        for row in snapshot.read(e.cell).map_err(bad)? {
            let namespace = (row.id.0 >> 32) as u32;
            let id = row.id.0 as u32;
            let (p, motion) = describe(e.cell, row, [0, 0], &radii)?;
            if let Some(motion) = motion {
                if namespace != CAST {
                    return Err("foreign mobile identity".into());
                }
                if initial {
                    cast.push((p, motion));
                }
                continue;
            }
            if namespace != segment + 1
                || id == 0
                || id as usize > PER_SEGMENT
                || std::mem::replace(&mut seen[id as usize - 1], true)
            {
                return Err("foreign or repeated road placement".into());
            }
            let k = (p.model.prefab - 3) as usize;
            let page = counts[k] as usize % PAGES;
            counts[k] += 1;
            pages[page].push(p);
        }
    }
    if counts != COUNTS {
        return Err("incomplete road section".into());
    }
    let pages = pages
        .into_iter()
        .map(|items| schema.prepare_page(items))
        .collect::<Result<_, _>>()?;
    Ok(Section { pages, cast })
}

#[derive(Clone, Copy)]
pub struct Course {
    pub stress: bool,
    pub span: u32,
    pub speed: u32,
    pub laps: u32,
}
impl Course {
    pub fn active(self) -> usize {
        ACTIVE + if self.stress { EXTRA } else { 0 }
    }
    pub fn dynamic(self) -> usize {
        if self.stress { 128 } else { 8 }
    }
    pub fn duration(self) -> Duration {
        Duration::from_secs_f64(
            DELAY * 2.
                + 2. * f64::from(self.laps * self.span) * CELL_METERS / f64::from(self.speed),
        )
    }
    fn offset(self, t: f64) -> f64 {
        let length = f64::from(self.span) * CELL_METERS;
        let d = ((t - DELAY) * f64::from(self.speed)).clamp(0., 2. * length * f64::from(self.laps));
        START + length - (d.rem_euclid(2. * length) - length).abs()
    }
}
pub struct Drive {
    pub lead: Entity,
    pub course: Course,
    pub crossings: u32,
    current: u32,
}
impl Drive {
    pub fn advance(&mut self, w: &mut World, time: FixedTime) -> Result<f64, GameError> {
        let distance = self
            .course
            .offset(time.tick as f64 * time.delta.as_secs_f64());
        let local = w
            .get_mut::<LocalTransform>(self.lead)
            .ok_or_else(|| GameError::Host("lost lead vehicle".into()))?;
        // A kinematic camera vehicle on the median, offset from traffic.
        local.0 = pose([-3.9, 0.65, -distance - 4.], 180., 1.);
        let center = segment(distance);
        self.crossings += self.current.abs_diff(center);
        self.current = center;
        Ok(distance)
    }
}
fn segment(offset: f64) -> u32 {
    (offset / CELL_METERS).floor() as u32
}

struct Pending {
    incoming: u32,
    outgoing: u32,
    receiver: mpsc::Receiver<Result<Section, String>>,
    ready: Option<Section>,
    start: Instant,
    started: bool,
}
pub struct Travel {
    resident: BTreeMap<u32, Vec<StaticPage>>,
    terrain: Vec<Entity>,
    pending: Option<Pending>,
    pub center: u32,
    watch: Vec<(Entity, Authored, RenderSlot)>,
    pub course: Course,
    pub distance: f64,
    pub completed: u32,
    pub applied: usize,
    pub waited: u64,
    pub loaded_us: u128,
    pub route_tick: u64,
    pub wheels_seen: usize,
    pub moving_bodies: usize,
    vehicle: Entity,
    pub lead: Entity,
    walker: Entity,
}
impl Travel {
    pub fn open(
        snapshot: &Snapshot,
        mut render: RenderWorld,
        course: Course,
    ) -> Result<(GameRuntime<Simulation>, Self), String> {
        if course.span == 0
            || course.span > SEGMENTS - LIVE
            || course.speed == 0
            || course.laps == 0
        {
            return Err("invalid course".into());
        }
        let mut app = GameApp::new(STEP).map_err(bad)?;
        let mut drivers = Drivers::default();
        let mut terrain = vec![];
        if snapshot.asset(FIRST_TILE).is_some() {
            use xrack::game::physics::Colliders;
            let tiles = (0..LIVE)
                .map(|n| Terrain::load(snapshot, FIRST_TILE + n))
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(bad)?;
            let meshes = tiles
                .iter()
                .map(Terrain::rigid_mesh)
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(bad)?;
            render.add_asset(
                FIRST_TILE,
                xrack::engine::RenderAsset::rigid_set(meshes)?.capacity(LIVE),
            )?;
            render.set_lighting(
                FIRST_TILE,
                Frame {
                    lights: city_load::lights(0.),
                    ambient: [0.43, 0.52, 0.68],
                    ..Default::default()
                },
            )?;
            for (i, tile) in tiles.iter().enumerate() {
                if tile.extent() != [CELL_METERS; 2]
                    || !tile.joins(&tiles[(i + 1) % tiles.len()], [0, -1])
                {
                    return Err("Mismatched terrain edge or cell dimensions".into());
                }
                terrain.push(app.world.spawn((
                    Model {
                        prefab: FIRST_TILE,
                        transform: Transform3D::default(),
                    },
                    RenderStyle {
                        radius: 96.,
                        binding: xrack::renderer::gpu_world::Instance {
                            mesh: i as u32,
                            ..Default::default()
                        },
                        tint: [0.32, 0.46, 0.24],
                        ..Default::default()
                    },
                    LocalTransform(tile_pose(i as u32)),
                    Body::new(
                        BodyMode::Fixed,
                        Shape::Box(Vector3D::new(CELL_METERS, 1., CELL_METERS)),
                    ),
                    Colliders(vec![tile.collision_shape(tile.extent()).map_err(bad)?].into()),
                )));
            }
        }
        let schema = render.schema();
        let mut resident = BTreeMap::new();
        for i in 0..LIVE {
            let section = read(snapshot, i, &schema, true)?;
            for (p, mut m) in section.cast {
                if course.stress {
                    if p.model.prefab <= 2 {
                        // Three additional sidewalk populations are spawned
                        // by the simulation, outside the million disk objects.
                        for (group, x) in [-20., 20., -32.].into_iter().enumerate() {
                            let mut extra = p;
                            extra.model.prefab = 2;
                            extra.source.key = PersistentId::authored(
                                CAST + 1 + group as u32,
                                p.source.key.0 as u32,
                            );
                            extra.style.clip.phase += group as f32 * 11.;
                            let mut motion = m;
                            motion.sidewalk = x;
                            motion.pos[0] += x;
                            extra.source.cell =
                                WorldPosition::new([0, 0], motion.pos).map_err(bad)?.cell;
                            spawn(&mut app.world, &mut drivers, extra, Some(motion));
                        }
                    } else {
                        let index = (p.source.key.0 as u32)
                            .checked_sub(1025)
                            .ok_or("invalid car id")?;
                        if (4..20).contains(&(index / 8)) {
                            m.collision = Some([0.92, 0.31, 2.1]);
                        }
                    }
                }
                spawn(&mut app.world, &mut drivers, p, Some(m));
            }
            resident.insert(
                i,
                section
                    .pages
                    .into_iter()
                    .map(|p| StaticPage::spawn(&mut app.world, p))
                    .collect(),
            );
        }
        if !drivers.complete(
            course.active() - PER_SEGMENT * LIVE as usize - 500,
            course.dynamic(),
        ) {
            return Err("incomplete road population".into());
        }
        let lead = drivers.lead().ok_or("missing lead")?;
        let walker = drivers.walker().ok_or("missing pedestrian")?;
        let vehicle = drivers.dynamic[0];
        app.world
            .insert(
                lead,
                LocalTransform(pose([-3.9, 0.65, -START - 4.], 180., 1.)),
            )
            .map_err(|_| "missing lead")?;
        app.world
            .insert(
                lead,
                Body::new(
                    BodyMode::Kinematic,
                    Shape::Box(Vector3D::new(1., 0.62, 4.2)),
                ),
            )
            .map_err(|_| "missing lead")?;
        app.world.spawn((
            LocalTransform::at(0., -0.5, -3000.),
            Body::new(BodyMode::Fixed, Shape::Box(Vector3D::new(42., 1., 8000.))),
        ));
        app.propagate();
        let stats = render.extract(&app.world, app.time(), 0., Default::default())?;
        if stats.visible != course.active() + terrain.len()
            || stats.batches != 7 + usize::from(!terrain.is_empty())
        {
            return Err(format!("invalid starting layout: {stats:?}"));
        }
        let mut watch = vec![];
        for id in [lead, walker, vehicle] {
            watch.push((
                id,
                *app.world.get::<Authored>(id).ok_or("missing marker")?,
                render.slot(id).ok_or("missing slot")?,
            ));
        }
        let mut host = Simulation::new(drivers).map_err(bad)?;
        host.drive = Some(Drive {
            lead,
            course,
            current: 1,
            crossings: 0,
        });
        let mut runtime = GameRuntime::new(app.attach_host(host));
        runtime.render = render;
        Ok((
            runtime,
            Self {
                resident,
                terrain,
                pending: None,
                watch,
                lead,
                walker,
                vehicle,
                center: 1,
                distance: START,
                course,
                completed: 0,
                applied: 0,
                waited: 0,
                loaded_us: 0,
                route_tick: 0,
                wheels_seen: 0,
                moving_bodies: 0,
            },
        ))
    }
    pub fn terrain_count(&self) -> usize {
        self.terrain.len()
    }
    /// One in-flight section. Predict the next request but do not evict until
    /// the actual vehicle has crossed a cell boundary. No waiting on the UI.
    pub fn update(
        &mut self,
        runtime: &mut GameRuntime<Simulation>,
        snapshot: &Arc<Snapshot>,
        pool: &Handle,
        rebuild: bool,
        limit: usize,
    ) -> Result<usize, String> {
        let now = segment(self.distance);
        let future = segment(
            self.course
                .offset(runtime.app.time().tick as f64 * STEP.as_secs_f64() + 0.65),
        );
        self.applied = 0;
        if self.pending.is_none() && (now != self.center || future != self.center) {
            let target = if now != self.center { now } else { future };
            let (incoming, outgoing) = if target > self.center {
                (self.center + 4, self.center - 1)
            } else {
                (self.center - 2, self.center + 3)
            };
            let (tx, receiver) = mpsc::sync_channel(1);
            let data = snapshot.clone();
            let schema = runtime.render.schema();
            let start = Instant::now();
            pool.spawn_blocking(move || {
                let _ = tx.send(read(&data, incoming, &schema, false));
            });
            self.pending = Some(Pending {
                incoming,
                outgoing,
                start,
                receiver,
                ready: None,
                started: false,
            });
        }
        let Some(job) = self.pending.as_mut() else {
            return Ok(0);
        };
        if job.ready.is_none() {
            match job.receiver.try_recv() {
                Ok(result) => {
                    job.ready = Some(result?);
                    self.loaded_us = job.start.elapsed().as_micros();
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("road worker terminated".into());
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if now != self.center {
                        self.waited += 1;
                    }
                    return Ok(0);
                }
            }
        }
        if !job.started && now == self.center {
            return Ok(0);
        }
        job.started = true;
        let section = job.ready.as_mut().ok_or("missing incoming section")?;
        let live = self
            .resident
            .get_mut(&job.outgoing)
            .ok_or("missing outgoing section")?;
        for _ in 0..if rebuild { PAGES } else { limit } {
            let i = PAGES - section.pages.len();
            let Some(page) = section.pages.pop_front() else {
                break;
            };
            let current = &mut live[i];
            self.applied += current.members().len();
            if rebuild {
                for &(id, _) in current.members() {
                    runtime.app.world.despawn(id);
                }
                *current = StaticPage::spawn(&mut runtime.app.world, page);
            } else {
                runtime
                    .render
                    .exchange_page(&mut runtime.app.world, current, page)?;
            }
        }
        if section.pages.is_empty() {
            let pages = self
                .resident
                .remove(&job.outgoing)
                .ok_or("missing section")?;
            self.resident.insert(job.incoming, pages);
            if let Some(&id) = self.terrain.get((job.outgoing % LIVE) as usize) {
                let next = tile_pose(job.incoming);
                let w = &mut runtime.app.world;
                w.get_mut::<LocalTransform>(id)
                    .ok_or("Missing terrain transform")?
                    .0 = next;
                *w.get_mut::<GlobalTransform>(id)
                    .ok_or("Missing terrain world pose")? = GlobalTransform::stationary(next);
            }
            self.center = if job.incoming > job.outgoing {
                self.center + 1
            } else {
                self.center - 1
            };
            self.completed += 1;
            self.pending = None;
        }
        Ok(self.applied)
    }
    pub fn check(&mut self, rt: &GameRuntime<Simulation>, alpha: f64) -> Result<(), String> {
        let tick = rt.app.time().tick;
        let w = &rt.app.world;
        if tick < self.route_tick || self.resident.len() != LIVE as usize {
            return Err("world clock or residency reset".into());
        }
        for &(id, auth, slot) in &self.watch {
            if w.get::<Authored>(id) != Some(&auth) || rt.render.slot(id) != Some(slot) {
                return Err("persistent actor lost identity or slot".into());
            }
        }
        let p = w
            .get::<GlobalTransform>(self.lead)
            .ok_or("lead pose missing")?
            .sample(tick, alpha)
            .origin();
        self.distance = -p.z - 4.;
        self.route_tick = tick;
        if tick > 0 {
            self.wheels_seen = self.wheels_seen.max(
                w.get::<WheelState>(self.vehicle)
                    .ok_or("wheel state lost")?
                    .grounded,
            );
            if w.get::<Velocity>(self.vehicle)
                .is_some_and(|v| v.linear.z.abs() > 0.01)
            {
                self.moving_bodies += 1;
            }
            if !w.has::<GlobalTransform>(self.walker)
                || rt.app.host.physics.body_count()
                    != self.course.dynamic() + 2 + self.terrain.len()
            {
                return Err("traffic or physics disconnected".into());
            }
        }
        Ok(())
    }
    pub fn finish(&self, rt: &GameRuntime<Simulation>) -> Result<(), String> {
        let expected = 2 * self.course.span * self.course.laps;
        let actual = rt
            .app
            .host
            .drive
            .as_ref()
            .ok_or("route state lost")?
            .crossings;
        if self.pending.is_some()
            || self.completed != expected
            || actual != expected
            || self.center != 1
            || self.wheels_seen == 0
            || self.moving_bodies == 0
        {
            return Err(format!(
                "incomplete drive: {} sections, {actual}/{expected} crossings, {} wheel contacts",
                self.completed, self.wheels_seen
            ));
        }
        for (i, &id) in self.terrain.iter().enumerate() {
            if rt.app.world.get::<LocalTransform>(id).map(|p| p.0) != Some(tile_pose(i as u32))
                || rt.render.slot(id).is_none()
            {
                return Err("Terrain failed to return with the original section".into());
            }
        }
        for (&segment, pages) in &self.resident {
            for &(id, owner) in pages.iter().flat_map(StaticPage::members) {
                if owner.key.0 >> 32 != u64::from(segment + 1)
                    || rt.app.world.get::<Authored>(id) != Some(&owner)
                    || rt.render.slot(id).is_none()
                {
                    return Err("stale scenery survived a return trip".into());
                }
            }
        }
        Ok(())
    }
}

#[test]
fn continuous_drive_keeps_actor_and_physics_state_round_trip()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let data = Arc::new(cook_sections(dir.path(), LIVE + 1, true)?);
    let workers = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()?;
    let mut render = RenderWorld::default();
    register(
        &mut render,
        "route-round-trip",
        true,
        false,
        Default::default(),
    )?;
    let course = Course {
        span: 1,
        laps: 1,
        speed: 128,
        stress: false,
    };
    let (mut runtime, mut route) = Travel::open(&data, render, course)?;
    let outgoing = route.resident[&0][0].members()[0];
    let retained = route.resident[&2][0].members()[0];
    let address = runtime.render.slot(retained.0);
    let names = runtime.render.extensions();
    let mut replaced = 0;
    for tick in 1..=105 {
        // Deterministic test time can advance faster than actual disk I/O.
        // Hold the clock at a late boundary until the pending read returns.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let before = route.waited;
            let n = route.update(&mut runtime, &data, workers.handle(), false, 1)?;
            if before == route.waited {
                assert!(n <= PER_SEGMENT.div_ceil(PAGES));
                replaced += n;
                break;
            }
            assert!(Instant::now() < deadline, "worker failed to finish");
            std::thread::sleep(Duration::from_millis(1));
        }
        let frame = runtime.step()?;
        assert_eq!(frame.time.tick, tick);
        assert_eq!(frame.render.visible, ACTIVE + LIVE as usize);
        assert!(!frame.render.reconciled);
        assert!(frame.render.inspected <= 1524 + LIVE as usize);
        assert_eq!(runtime.render.slot(retained.0), address);
        route.check(&runtime, 1.)?;
    }
    route.finish(&runtime)?;
    assert_eq!(replaced, 2 * PER_SEGMENT);
    assert!(!runtime.app.world.contains(outgoing.0));
    assert!(runtime.render.slot(outgoing.0).is_none());
    let returned = route.resident[&0][0].members()[0];
    assert_eq!(returned.1, outgoing.1);
    assert_ne!(returned.0, outgoing.0);
    assert_eq!(runtime.render.extensions(), names);
    runtime.shutdown()?;
    assert_eq!(runtime.app.host.physics.body_count(), 0);
    assert_eq!(runtime.render.batches().count(), 0);
    Ok(())
}
