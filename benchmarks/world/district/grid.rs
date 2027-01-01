//! Two independently moving streaming sources, a shared simulation and
//! renderer. The map is deliberately placed far from integer cell zero.
use super::*;
use crate::{Options, Recording};
use city_ui::CityProbe;
use std::{cell::RefCell, rc::Rc, sync::Arc};
use tokio::runtime::Builder;
use xrack::{
    ecs::Entity,
    engine::{GameRuntime, GridBudget, WorldGrid},
    game::{
        content::hlod::{Hlod, Layer, ProxyRule},
        partition::{CELL_METERS, SimulationTier, StreamingSource},
        physics::PhysicsBridge,
        transform::GlobalTransform,
    },
    platform::{FrameProfileOptions, GameWindowOptions, PresentationProfile, run_game_window},
};
const BASE: Cell = [1_000_000_000, -1_000_000_000];
const SIDE: u32 = 32;
const TOTAL: u32 = 1_000_000;
const DURATION: f64 = 16.;
const TRAVEL: f64 = 12.;
const KINDS: [Kind; 4] = [Kind::Tower, Kind::Tree, Kind::Bed(0), Kind::Car];

fn layer(bins: u16) -> Layer {
    [
        (
            2,
            ProxyRule {
                asset: 2,
                bins: bins.min(8),
                max_scale: 1.35,
            },
        ),
        (
            3,
            ProxyRule {
                asset: 3,
                bins,
                max_scale: 2.5,
            },
        ),
    ]
    .into_iter()
    .collect()
}
fn random(mut v: u32) -> f64 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb352d);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846ca68b);
    v ^= v >> 16;
    f64::from(v) / (f64::from(u32::MAX) + 1.)
}
pub fn cook(path: &Path) -> std::io::Result<Snapshot> {
    let original = Snapshot::open(path)?;
    if original.revision().is_some() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "use a fresh grid directory",
        ));
    }
    let mut edit = original.edit();
    let cells = SIDE * SIDE;
    for i in 0..cells {
        let cell = [BASE[0] + i64::from(i % SIDE), BASE[1] + i64::from(i / SIDE)];
        let n = (i + 1) * TOTAL / cells - i * TOTAL / cells;
        let n = if (i % SIDE + i / SIDE).is_multiple_of(2) {
            n + 350
        } else {
            n - 350
        };
        let mut placements = Vec::with_capacity(n as usize);
        for j in 0..n {
            let seed = (i * 2048 + j) * 8;
            let r = |k| random(seed + k);
            let (mesh, x, z, scale) = if j < 4 + i % 3 {
                (
                    1,
                    24. + f64::from(j % 3) * 39.,
                    30. + f64::from(j / 3) * 68.,
                    0.6 + r(1) * 0.69,
                )
            } else {
                (
                    if j < 28 + i % 11 { 2 } else { 3 },
                    r(1) * CELL_METERS,
                    r(2) * CELL_METERS,
                    0.7 + r(3) * 0.67,
                )
            };
            let mut row = Object::new(PersistentId::authored(i + 1, j + 1), mesh, [x, 0., z]);
            row.scale = scale;
            row.yaw = if mesh == 1 { 0. } else { r(4) * 360. };
            row.tint = [5, 6, 7].map(|k| (165. + r(k) * 90.) as u8);
            placements.push(row);
        }
        edit.set(cell, placements)?;
    }
    let snapshot = edit.commit()?;
    Hlod::bake(&snapshot, &layer(12), &layer(4))?;
    Ok(snapshot)
}
fn positions(t: f64) -> Result<[WorldPosition; 2], String> {
    let tau = std::f64::consts::TAU;
    let a = ((t - 2.) / TRAVEL).clamp(0., 1.) * tau;
    let dx = 5. * a.sin();
    let dz = 4. * (a * 2.).sin();
    let point = |x: f64, z: f64| {
        WorldPosition::new(
            BASE,
            [(16.5 + x) * CELL_METERS, 0.65, (16.5 + z) * CELL_METERS],
        )
        .map_err(|e| e.to_string())
    };
    Ok([point(dx, dz)?, point(-dx + 0.04, -dz + 0.02)?])
}
struct Demo {
    rt: GameRuntime<PhysicsBridge>,
    grid: WorldGrid,
    players: [Entity; 2],
    first: Option<Instant>,
    last: Option<Instant>,
    fixed: bool,
    predict: bool,
    forecast: Option<[Cell; 2]>,
    report: Recording,
    counters: Vec<(u64, u64, u64)>,
    error: Option<String>,
    complete: bool,
    rebases: u32,
    overlap: bool,
    separate: bool,
    start_cells: Vec<(Cell, SimulationTier)>,
    settling: Option<Instant>,
}
fn sources(players: [WorldPosition; 2]) -> [StreamingSource; 2] {
    players.map(|p| StreamingSource {
        center: p.cell,
        full: 2,
        reduced: 3,
        background: 4,
        retain: 4,
    })
}
fn register(render: &mut RenderWorld) -> Result<(), String> {
    for (i, kind) in KINDS.into_iter().enumerate() {
        let key = i as u32 + 1;
        let cap = [1500, 8500, 32768, 2][i];
        render.register(key, move |index| {
            kind.register_capacity(&format!("city-grid/{index}"), cap)
        })?;
        render.set_light_group(key, Some("city-grid"))?;
        render.set_lighting(
            key,
            Frame {
                ambient: [0.46, 0.5, 0.62],
                indirect_gain: 0.48,
                ..Default::default()
            },
        )?;
    }
    Ok(())
}
fn spawn(w: &mut World, p: WorldPosition, origin: Cell) -> Entity {
    let pos = p.relative_to(origin);
    w.spawn((
        p,
        LocalTransform(pose(pos, 0., 1.)),
        Body::new(BodyMode::Kinematic, Shape::Box(Vector3D::new(1.8, 0.6, 4.))),
        Model {
            prefab: 4,
            transform: Transform3D::IDENTITY,
        },
        RenderStyle {
            radius: 2.5,
            ..Default::default()
        },
    ))
}
impl Demo {
    fn new(opt: &Options, pool: &tokio::runtime::Runtime) -> Result<Self, String> {
        let snapshot = Arc::new(Snapshot::open(&opt.world).map_err(|e| e.to_string())?);
        if snapshot.cells().len() != (SIDE * SIDE) as usize
            || snapshot
                .cells()
                .iter()
                .map(|c| c.objects.len())
                .sum::<usize>()
                != TOTAL as usize
        {
            return Err("expected a cooked grid world".into());
        }
        let hlod = if opt.full_detail {
            None
        } else {
            Some(Hlod::open(&snapshot).map_err(|e| e.to_string())?)
        };
        let first = positions(0.)?;
        let origin = first[0].cell;
        let budget = GridBudget {
            cache_bytes: 144 << 20,
            workers: 6,
            max_cells: 180,
            max_launches: 6,
            max_commits: 8,
            max_rows: 5200,
            work: Duration::from_micros(2400),
            target: Duration::from_micros(14_000),
            rebase_at: 4,
        };
        let radii = KINDS.map(Kind::radius);
        let mut grid = WorldGrid::new(snapshot, hlod, origin, budget, move |row, _| {
            if !(1..=3).contains(&row.asset) {
                return Err("unknown landscape mesh".into());
            }
            Ok(RenderStyle {
                tint: row.tint.map(|v| f32::from(v) / 225.),
                radius: radii[row.asset as usize - 1],
                ..Default::default()
            })
        })?;
        let physics =
            PhysicsBridge::new(Vector3D::new(0., -9.81, 0.), STEP).map_err(|e| e.to_string())?;
        let mut app = GameApp::with_host(STEP, physics).map_err(|e| e.to_string())?;
        let players = first.map(|p| spawn(&mut app.world, p, origin));
        let mut rt = GameRuntime::new(app);
        register(&mut rt.render)?;
        rt.advance(Duration::ZERO).map_err(|e| e.to_string())?;
        let begin = Instant::now();
        loop {
            let report = grid.update(&mut rt, &sources(first), None)?;
            if !report.failures.is_empty() || begin.elapsed() > Duration::from_secs(20) {
                return Err(format!("failed to prepare grid: {report:?}"));
            }
            if report.deferred == 0 {
                println!(
                    "start_us={} cells={:?} instances={} batches={}",
                    begin.elapsed().as_micros(),
                    report.detail,
                    report.instances,
                    rt.render.batches().count()
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let start_cells = grid.cells().map(|(c, t, _)| (c, t)).collect();
        let counters = rt.render.batches().map(|_| (0, 0, 0)).collect();
        let report = Recording::start(
            pool.handle(),
            opt.report.as_deref(),
            concat!(
                "at_us,dt_us,tick,dropped_us,sim_us,extract_us,grid_us,origin_x,origin_z,rebase,source_dx,source_dz,",
                "near,medium,far,instances,deferred,commits,released,rows,row_limit,launched,read_bytes,cache_bytes,shards,gpu_bytes,prior_upload_bytes,prior_visible,callback_us,prior_index_bytes,prefetched"
            ),
        )?;
        Ok(Self {
            rt,
            grid,
            first: None,
            last: None,
            fixed: opt.fixed_budget,
            predict: opt.predict,
            forecast: None,
            report,
            players,
            counters,
            error: None,
            complete: false,
            rebases: 0,
            overlap: false,
            separate: false,
            start_cells,
            settling: None,
        })
    }
    fn observe(&self) -> Result<(u64, u64, u64), String> {
        let stats = self.rt.render.statistics();
        if self.counters.len() != stats.len() {
            return Err("unexpected shard change".into());
        }
        let mut bytes = 0;
        let mut visible = 0;
        let mut indices = 0;
        for ((_, _, s), &(draw, prior, last_indices)) in stats.into_iter().zip(&self.counters) {
            if let Some(e) = s.last_error {
                return Err(e);
            }
            if self.report.frames > 0 && s.draws != draw + 1 {
                return Err(format!("missing grid draw: {} following {draw}", s.draws));
            }
            bytes += s
                .actor_bytes
                .checked_sub(prior)
                .ok_or("actor counter reset")?;
            visible += u64::from(s.visible);
            indices += s
                .actor_index_bytes
                .checked_sub(last_indices)
                .ok_or("index byte counter reset")?;
        }
        Ok((bytes, visible, indices))
    }
    fn frame(&mut self, ui: &mut CityProbe) -> Result<(), String> {
        // The window may close before the final callback is submitted.
        // Wait for every shard to acknowledge that draw on the next pulse.
        if self.complete {
            self.observe()?;
            ui.set_finished(true);
            return Ok(());
        }
        let now = Instant::now();
        let (elapsed, dt) = match (self.first, self.last.replace(now)) {
            (Some(first), Some(last)) => (now - first, now - last),
            (None, Some(_)) => {
                self.first = Some(now);
                (Duration::ZERO, Duration::ZERO)
            }
            _ => (Duration::ZERO, Duration::ZERO),
        };
        let (bytes, visible, indices) = self.observe()?;
        let t = elapsed.as_secs_f64();
        let players = positions(t)?;
        for (id, p) in self.players.into_iter().zip(players) {
            let world = &mut self.rt.app.world;
            *world
                .get_mut::<WorldPosition>(id)
                .ok_or("lost world position")? = p;
            let local = p.relative_to(self.grid.origin());
            *world
                .get_mut::<LocalTransform>(id)
                .ok_or("lost local transform")? = LocalTransform(pose(local, 0., 1.));
        }
        let sample = self.rt.advance(dt).map_err(|e| e.to_string())?;
        if sample.render.reconciled || sample.render.inspected > 2 {
            return Err(format!("unexpected full projection: {:?}", sample.render));
        }
        if self.predict {
            let future = positions(t + 0.2)?;
            let cells = future.map(|p| p.cell);
            if self.forecast != Some(cells) {
                self.grid.predict(&sources(future))?;
                self.forecast = Some(cells);
            }
        }
        let g = self
            .grid
            .update(&mut self.rt, &sources(players), (!self.fixed).then_some(dt))?;
        if !g.failures.is_empty() {
            return Err(format!("grid failures: {:?}", g.failures));
        }
        let rebased = g.shift != [0.; 3];
        self.rebases += u32::from(rebased);
        let dx = players[0].cell[0].abs_diff(players[1].cell[0]);
        let dz = players[0].cell[1].abs_diff(players[1].cell[1]);
        self.overlap |= dx == 0 && dz == 0;
        self.separate |= dx.max(dz) >= 9;
        let [x, _, z] = players[0].relative_to(g.origin);
        for (id, p) in self.players.into_iter().zip(players) {
            let actual = self
                .rt
                .app
                .world
                .get::<GlobalTransform>(id)
                .ok_or("missing player pose")?
                .current
                .origin();
            let [a, _, b] = p.relative_to(g.origin);
            if (actual.x - a).abs() > 1e-5
                || (actual.z - b).abs() > 1e-5
                || self.rt.render.slot(id).is_none()
            {
                return Err("player drift after origin shift".into());
            }
        }
        let names = self.rt.render.extensions();
        if ui.get_extensions() != names {
            ui.set_extensions(names);
        }
        ui.set_track(x);
        ui.set_pan(x + 8. * (t * 0.45).sin());
        ui.set_travel(-z);
        let mut lights = city_load::lights(t as f32);
        for light in &mut lights {
            light.position[0] += x as f32;
            light.position[2] += z as f32;
        }
        self.counters.clear();
        for (_, _, gpu) in self.rt.render.batches() {
            gpu.focus_lighting(Some([x as f32, 11.5, z as f32 - 25.]))?;
            gpu.set_lights(&lights)?;
            let s = gpu.statistics();
            self.counters
                .push((s.draws, s.actor_bytes, s.actor_index_bytes));
        }
        let usage = self.grid.usage();
        let memory = self.rt.render.reservation();
        let [near, medium, far] = g.detail;
        self.report.push(format!(
            concat!(
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},",
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}"
            ),
            elapsed.as_micros(),
            dt.as_micros(),
            sample.time.tick,
            sample.step.dropped.as_micros(),
            sample.simulation.as_micros(),
            sample.extraction.as_micros(),
            g.elapsed.as_micros(),
            g.origin[0],
            g.origin[1],
            u8::from(rebased),
            dx,
            dz,
            near,
            medium,
            far,
            g.instances,
            g.deferred,
            g.committed,
            g.released,
            g.rows,
            g.cost_limit,
            g.launched,
            g.read_bytes,
            usage.resident_bytes + usage.loading_bytes,
            self.counters.len(),
            memory.buffer_bytes,
            bytes,
            visible,
            now.elapsed().as_micros(),
            indices,
            g.prefetched
        ))?;
        if t >= DURATION {
            if g.deferred != 0 {
                if now.duration_since(*self.settling.get_or_insert(now)) > Duration::from_secs(5) {
                    return Err("grid did not settle".into());
                }
                return Ok(());
            }
            if !self.overlap
                || !self.separate
                || self.rebases == 0
                || self.rt.app.host.body_count() != 2
                || self.start_cells
                    != self
                        .grid
                        .cells()
                        .map(|(c, t, _)| (c, t))
                        .collect::<Vec<_>>()
            {
                return Err("incomplete round trip".into());
            }
            println!(
                "finished: rebases={} resident={} cells={:?} tick={} draws={}",
                self.rebases, g.instances, g.detail, sample.time.tick, self.report.frames
            );
            self.complete = true;
        }
        Ok(())
    }
}
pub fn run(opt: Options) -> Result<(), String> {
    let pool = Builder::new_current_thread()
        .max_blocking_threads(8)
        .build()
        .map_err(|e| e.to_string())?;
    let _enter = pool.enter();
    let demo = Demo::new(&opt, &pool)?;
    drop(_enter);
    let mut ui = CityProbe::new();
    ui.set_playing(true);
    ui.set_grid(true);
    ui.set_uhd(opt.uhd);
    ui.set_extensions(demo.rt.render.extensions());
    let profile = FrameProfileOptions {
        output: opt.report,
        presentation: if opt.gpu {
            PresentationProfile::PresentedAndGpu
        } else {
            PresentationProfile::Presented
        },
        ..Default::default()
    };
    let state = Rc::new(RefCell::new(demo));
    let frame = state.clone();
    let _connection = ui.advance().connect_component(ui.as_weak(), move |ui, _| {
        let mut demo = frame.borrow_mut();
        if let Err(e) = demo.frame(ui) {
            demo.error = Some(e);
            ui.set_finished(true);
        }
    });
    run_game_window(ui, GameWindowOptions::default(), profile)?;
    let mut demo = state.borrow_mut();
    demo.report.finish(&pool)?;
    if let Some(e) = demo.error.take() {
        return Err(e);
    }
    if !demo.complete {
        return Err("incomplete grid window".into());
    }
    demo.rt.shutdown().map_err(|e| e.to_string())?;
    if demo.rt.render.batches().count() != 0 || demo.rt.app.host.body_count() != 0 {
        return Err("grid resource leak".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack::{
        Component, Value,
        engine::{MemoryLimits, StaticPage},
    };
    type Test = Result<(), Box<dyn std::error::Error>>;
    fn sample() -> Result<(tempfile::TempDir, Arc<Snapshot>, Hlod), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let base = Snapshot::open(dir.path())?;
        let mut edit = base.edit();
        for x in -2i64..=2 {
            for z in -2i64..=2 {
                let cell = [BASE[0] + x, BASE[1] + z];
                let ns = ((x + 2) * 5 + z + 3) as u32;
                edit.set(
                    cell,
                    (1..=3 + ns % 5)
                        .map(|i| Object::new(PersistentId::authored(ns, i), 3, [i as f64, 0., 1.]))
                        .collect(),
                )?;
            }
        }
        let world = Arc::new(edit.commit()?);
        Hlod::bake(&world, &layer(12), &layer(4))?;
        let catalog = Hlod::open(&world)?;
        Ok((dir, world, catalog))
    }
    fn render() -> Result<GameRuntime, String> {
        let mut rt = GameRuntime::new(GameApp::new(STEP).map_err(|e| e.to_string())?);
        rt.render.register(3, |i| {
            Kind::Bed(0).register_capacity(&format!("grid-tests/{i}"), 5)
        })?;
        rt.advance(Duration::ZERO).map_err(|e| e.to_string())?;
        Ok(rt)
    }
    fn settle(
        grid: &mut WorldGrid,
        rt: &mut GameRuntime,
        sources: &[StreamingSource],
    ) -> Result<(), String> {
        let start = Instant::now();
        loop {
            let r = grid.update(rt, sources, Some(Duration::from_millis(28)))?;
            if !r.failures.is_empty() {
                return Err(format!("{:?}", r.failures));
            }
            assert!(r.committed <= 2 && r.rows <= 16);
            assert!(r.launched <= 2);
            if r.deferred == 0 {
                break;
            }
            if start.elapsed() > Duration::from_secs(5) {
                return Err("grid stalled".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }
    #[test]
    fn source_union_cancels_stale_loads_rebases_and_downgrades_without_duplicate_ids() -> Test {
        let (_dir, snapshot, hlod) = sample()?;
        assert_eq!(
            hlod.read(&snapshot, BASE, SimulationTier::Background)?
                .len(),
            1
        );
        let mut rt = render()?;
        let mut grid = WorldGrid::new(
            snapshot.clone(),
            Some(hlod),
            BASE,
            GridBudget {
                cache_bytes: 1 << 20,
                max_cells: 26,
                max_commits: 2,
                max_rows: 16,
                workers: 2,
                max_launches: 2,
                rebase_at: 1,
                ..Default::default()
            },
            |_, _| Ok(RenderStyle::default()),
        )?;
        let a = StreamingSource {
            center: BASE,
            full: 0,
            reduced: 1,
            background: 1,
            retain: 1,
        };
        let b = StreamingSource {
            center: [BASE[0] + 1, BASE[1] + 1],
            ..a
        };
        let first = grid.update(&mut rt, &[a], Some(Duration::from_millis(32)))?;
        assert_eq!((first.launched, first.cost_limit), (2, 8));
        let cancelled = grid.update(&mut rt, &[], Some(Duration::from_millis(1)))?;
        assert_eq!(cancelled.cancelled, 2);
        assert_eq!(grid.cells().count(), 0);
        assert_eq!(cancelled.cost_limit, 10);
        settle(&mut grid, &mut rt, &[a, a])?;
        assert_eq!(grid.cells().count(), 9);
        let unchanged = grid
            .cells()
            .find(|(c, _, _)| *c == BASE)
            .unwrap()
            .2
            .members()[0]
            .0;
        settle(&mut grid, &mut rt, &[a, b])?;
        assert_eq!(grid.cells().count(), 14);
        assert_eq!(
            grid.cells()
                .filter(|(_, t, _)| *t == SimulationTier::Full)
                .count(),
            2
        );
        let rebase = grid.update(&mut rt, &[b, a], None)?;
        assert_eq!(rebase.shift, [-128., 0., -128.]);
        assert_eq!(rebase.committed, 0);
        let p = rt
            .app
            .world
            .get::<Model>(unchanged)
            .unwrap()
            .transform
            .origin();
        assert_eq!((p.x, p.z), (-127., -127.));
        assert_eq!(rt.advance(Duration::ZERO)?.render.inspected, 0);
        settle(&mut grid, &mut rt, &[b])?;
        assert_eq!(grid.cells().count(), 9);
        assert!(!rt.app.world.contains(unchanged));
        let ids = grid
            .cells()
            .flat_map(|(_, _, p)| p.members())
            .map(|(_, a)| a.key)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(ids.len(), rt.app.world.len());
        assert_eq!(rt.render.references(3), ids.len());
        let invalid = StreamingSource { full: 2, ..b };
        assert!(grid.update(&mut rt, &[invalid], None).is_err());
        assert_eq!(grid.cells().count(), 9);
        settle(&mut grid, &mut rt, &[])?;
        assert!(rt.app.world.is_empty());
        assert_eq!(rt.render.batches().count(), 0);
        assert_eq!(rt.render.reservation().buffer_bytes, 0);
        Ok(())
    }
    #[test]
    fn page_growth_and_compaction_preserve_tail_identity_and_rollback_budget_failures() -> Test {
        let mut rt = render()?;
        let schema = rt.render.schema();
        let prepare = |start: u32, n: u32| {
            schema.prepare_page(
                (start..start + n)
                    .map(|i| StaticPlacement {
                        model: Model {
                            prefab: 3,
                            transform: pose([i as f64, 0., 0.], 0., 1.),
                        },
                        source: Authored {
                            cell: BASE,
                            key: PersistentId::authored(1, i),
                        },
                        style: RenderStyle::default(),
                    })
                    .collect(),
            )
        };
        let mut left = StaticPage::default();
        let mut right = StaticPage::default();
        let limits = MemoryLimits::default();
        let change = |rt: &mut GameRuntime, page: &mut StaticPage, from, n, budget| {
            rt.render
                .replace_page(&mut rt.app.world, page, Some(prepare(from, n)?), budget)
        };
        change(&mut rt, &mut left, 1, 4, limits)?;
        change(&mut rt, &mut right, 41, 7, limits)?;
        assert_eq!(rt.render.batches().count(), 3);
        let before = rt.app.world.revision();
        let active = rt.render.extensions();
        let budget = MemoryLimits {
            gpu_bytes: rt.render.reservation().buffer_bytes + rt.render.reservation().atlas_bytes,
            ..limits
        };
        assert!(change(&mut rt, &mut left, 101, 14, budget).is_err());
        assert_eq!(rt.app.world.revision(), before);
        assert_eq!(rt.render.extensions(), active);
        let last = right.members().last().unwrap().0;
        let stats = change(&mut rt, &mut left, 21, 1, limits)?;
        assert_eq!((stats.released, stats.updated), (1, 3));
        assert!(rt.app.world.contains(last));
        assert!(rt.render.slot(last).unwrap().batch < 2);
        for n in [0, 8, 12, 1, 4, 0] {
            change(&mut rt, &mut left, 101, n, limits)?;
            let slots = right
                .members()
                .iter()
                .chain(left.members())
                .map(|&(id, owner)| {
                    assert_eq!(*rt.app.world.get::<Authored>(id).unwrap(), owner);
                    let s = rt.render.slot(id).unwrap();
                    (s.batch, s.row)
                })
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(slots.len(), (n + 7) as usize);
            assert_eq!(
                rt.render
                    .batches()
                    .map(|(_, _, gpu)| gpu.actor_count())
                    .sum::<usize>(),
                slots.len()
            );
            assert!(!rt.advance(Duration::ZERO)?.render.reconciled);
        }
        Ok(())
    }
    #[test]
    fn hlod_rejects_stale_catalog_and_corrupted_proxy() -> Test {
        let (dir, snapshot, hlod) = sample()?;
        let count = hlod.cost(BASE, SimulationTier::Reduced).unwrap().1;
        assert!(count < snapshot.read(BASE)?.len());
        let mut edit = snapshot.edit();
        edit.set(BASE, vec![])?;
        let changed = edit.commit()?;
        assert!(Hlod::open(&changed).is_err());
        assert!(
            hlod.read(&changed, BASE, SimulationTier::Background)
                .is_err()
        );
        std::fs::write(dir.path().join("hlod.json"), b"broken")?;
        assert!(Hlod::open(&snapshot).is_err());
        Ok(())
    }
    #[test]
    fn moving_grid_camera_matches_aot_and_interpreter() -> Test {
        let prepared = xrack_compiler::prepare_preview(
            include_str!("../../../tests/support/city/viewport.xr"),
            "city/viewport.xr",
            Default::default(),
        )?;
        let other =
            xrack_interpreter::Program::from_module(&prepared.module)?.create("CityProbe")?;
        let mut native = CityProbe::new();
        native.set_grid(true);
        other.set("grid", Value::Bool(true))?;
        for (x, d) in [(-380., 390.), (4., 0.), (89., -13.)] {
            native.set_track(x);
            native.set_travel(d);
            other.set("track", Value::Float(x))?;
            other.set("travel", Value::Float(d))?;
            for scene in [native.render_shared(), other.render_shared()] {
                let view = scene.child_at(0).ok_or("no viewport")?;
                let Some(xrack::PropertyRef::SceneObjects(model)) = view.properties.get("model")
                else {
                    return Err("no 3D model".into());
                };
                let eye = model
                    .camera("camera", [1280., 720.])
                    .ok_or("missing camera")?
                    .eye_position();
                assert_eq!(eye, [x as f32, 58., 55. - d as f32]);
                assert_eq!(model.node_position("park").ok_or("no ground")?.x, x);
            }
        }
        Ok(())
    }

    #[test]
    fn prediction_does_not_move_or_activate_a_world_and_is_consumed_on_entry() -> Test {
        let (_dir, snapshot, hlod) = sample()?;
        let mut rt = render()?;
        let other = [BASE[0] - 1, BASE[1] + 1];
        let mut grid = WorldGrid::new(
            snapshot,
            Some(hlod),
            BASE,
            GridBudget {
                rebase_at: 1,
                ..Default::default()
            },
            |_, _| Ok(RenderStyle::default()),
        )?;
        let target = StreamingSource {
            center: other,
            full: 0,
            reduced: 0,
            background: 0,
            retain: 0,
        };
        grid.predict(&[target])?;
        let first = grid.update(&mut rt, &[], None)?;
        assert_eq!(
            (first.prefetched, first.committed, first.origin),
            (1, 0, BASE)
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while grid.usage().loading_bytes > 0 {
            assert!(Instant::now() < deadline);
            grid.update(&mut rt, &[], None)?;
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(grid.cells().count(), 0);
        assert!(rt.app.world.is_empty());
        let loaded = grid.update(&mut rt, &[target], None)?;
        assert_eq!(
            (
                loaded.launched,
                loaded.committed,
                loaded.deferred,
                loaded.origin
            ),
            (0, 1, 0, other)
        );
        assert_eq!(loaded.shift, [128., 0., -128.]);
        let mut foreign = render()?;
        assert!(grid.update(&mut foreign, &[], None).is_err());
        assert_eq!(grid.cells().count(), 1);
        grid.predict(&[])?;
        settle(&mut grid, &mut rt, &[])?;
        assert_eq!(grid.usage().resident_bytes, 0);
        Ok(())
    }
}
