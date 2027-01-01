mod authored;
use authored::authoring_origins;
pub use authored::start_simulation;
mod atlas;
mod skirmish;
#[cfg(feature = "studio")]
pub mod viewport;
pub use realm::House;
pub use skirmish::{Arena, Bot};
pub mod balance;

pub const PALETTE: &[&str] = &[
    "wood",
    "mine",
    "chest",
    "camp1",
    "camp2",
    "camp3",
    "beacon",
    "spring",
    "caravan",
    "outpost",
    "keep",
    "tower",
    "guard",
    "mystic",
    "worker",
    "hero",
    "actor",
    "frostcaller",
    "ranger",
];
mod battle;
mod bindings;
mod commands;
mod debug_seat;
pub use bindings::TrialState;
mod director;
mod doctrine;
mod duel;
pub use debug_seat::DebugSeat;
mod expedition;
mod frontier;
mod heroes;
mod link;
mod maps;
mod orders;
mod player_thread;
mod project_tape;
mod quartermaster;
mod realm;
mod room;
mod routing;
mod tactics;
mod terrain;
mod vision;
mod wilds;

use battle::{Battle, Kind, Order, Pos, Status};
use ironwood_ui::{
    CampView, CardEntry, Effect, Figure, Guide, Ironwood, Landmark, Mark, PackSlot, Remnant,
    Treasure,
};
use ironwood_ui::{Squad, SystemLine, UnitSlot};
#[cfg(feature = "live-ui")]
use ironwood_ui_live as ironwood_ui;
use link::Event;
use std::{cell::RefCell, rc::Rc};
use xrack_assets::{TerrainCell, TerrainStream};
use xrack_runtime::SceneScope;

const CELL_SIZE: f64 = 5.;

fn spell_geometry(kind: i64) -> std::io::Result<xrack_runtime::MeshAsset3D> {
    thread_local! {
        static MESHES: std::cell::RefCell<std::collections::BTreeMap<i64,xrack_runtime::MeshAsset3D>>=Default::default();
    }
    MESHES.with_borrow_mut(|cache| -> std::io::Result<_> {
        if let Some(asset) = cache.get(&kind) {
            return Ok(asset.clone());
        }
        let asset = atlas::spell_mesh(kind)?;
        cache.insert(kind, asset.clone());
        Ok(asset)
    })
}

fn spell_crest(fx: &Effect) -> std::io::Result<ironwood_ui::Surge> {
    let model = spell_geometry(fx.kind)?;
    let t = fx.phase.clamp(0., 1.);
    let (height, spin, rise) = match fx.kind {
        2 | 9 => (2.8 * (1. - (2. * t - 1.).powi(2)), 41., 0.),
        4 | 10 => (2.3 * (t * 5.).min(1.) * (1. - t * t), 4., 0.),
        6 => (2.1 * (t * 4.).min(1.), -67., 0.),
        7 => (fx.radius * 0.74, 48., 0.),
        8 => (1.5, 167., 0.28 * t),
        _ => (1.65, 95., 1.14 * t),
    };
    Ok(ironwood_ui::Surge {
        model,
        x: fx.x,
        z: fx.z,
        y: fx.altitude + 0.09 + rise,
        radius: fx.radius,
        height: height.max(0.08),
        spin: t * spin,
        alpha: 1. - t * t,
    })
}

/// A spell submits two bounded bursts. The renderer derives all particle
/// positions, sizes and opacity from the simulation time and stable seeds.
fn spell_emitters(effects: &[Effect], tick: u32) -> Vec<ironwood_ui::SpellEmitter> {
    use ironwood_ui::{SpellBurst, SpellEmitter};
    use xrack_runtime::{Color, Point3D, Vector3D};
    thread_local! {
        static BURSTS:[xrack_runtime::VecModel<SpellBurst>;2]=[
            vec![SpellBurst{time:0.,count:64}].into(),
            vec![SpellBurst{time:0.07,count:36}].into(),
        ];
    }
    let mut emitters = Vec::new();
    for fx in effects
        .iter()
        .filter(|fx| matches!(fx.kind,2..=4|6..=11))
        .take(16)
    {
        let age = (fx.phase * 14.).round() as u32;
        let birth = tick.saturating_sub(age);
        let seed = (fx.x * 100.).round() as i64 * 31
            + (fx.z * 100.).round() as i64 * 73
            + fx.kind * 2039
            + i64::from(birth);
        let (tint, core, spread, up, gravity) = match fx.kind {
            2 | 9 => (0xff8a24ed, 0xffe9aaff, 5.8, 4.9, -15.),
            4 | 10 => (
                if fx.kind == 10 {
                    0xa672ffff
                } else {
                    0x51c9ffed
                },
                0xd7faffff,
                4.4,
                2.8,
                -8.7,
            ),
            3 | 7 => (0x49bfffc0, 0xaafffaff, 3.1, 2.0, 1.9),
            _ => (0x80d345e0, 0xecffb6ff, 2.7, 1.8, 2.2),
        };
        for bright in [false, true] {
            let velocity = if bright { spread * 0.65 } else { spread };
            emitters.push(SpellEmitter {
                position: Point3D::new(fx.x, fx.altitude + 0.25, fx.z),
                color: Color(if bright { core } else { tint }),
                lifetime: if bright { 0.51 } else { 0.62 },
                size: if bright { 0.087 } else { 0.145 },
                end_size: 0.012,
                size_variation: 0.038,
                start_time: f64::from(birth) / 20.,
                bursts: BURSTS.with(|patterns| patterns[usize::from(bright)].clone()),
                seed: (seed + if bright { 499 } else { 0 }).rem_euclid(1 << 30),
                intensity: if bright { 4.6 } else { 2.1 },
                velocity: Vector3D::new(0., up, 0.),
                velocity_spread: Vector3D::new(velocity, up * 0.72, velocity),
                gravity: Vector3D::new(0., gravity, 0.),
                fade_out: 0.27,
                max_particles: 64,
            });
        }
    }
    emitters
}

fn pulse_radius(phase: f64, extent: f64) -> f64 {
    (1. - (1. - phase).powi(5) * 0.6) * extent
}

// Replacing a VecModel changes its row identities even when every value is
// equal. Only reuse interactive rows while their owning selection is stable.
fn publish_rows<T: PartialEq>(
    ui: &mut Ironwood,
    same_owner: bool,
    read: fn(&Ironwood) -> Vec<T>,
    write: fn(&mut Ironwood, Vec<T>),
    rows: Vec<T>,
) {
    if !same_owner || read(ui) != rows {
        write(ui, rows);
    }
}

/// Typed hosts patch the stable ECS projection. The live ABI exposes
/// value snapshots, so avoid publishing identical snapshots there.
fn display_fraction(seconds: f64) -> f64 {
    let ns = std::time::Duration::from_secs_f64(seconds).as_nanos();
    (ns % 50_000_000) as f64 / 50_000_000.
}

// These visual delegates have no handlers, local state or identity outside
// the draw list. Retain each slot and update its inputs. Interactive lists
// and actual units keep their own keyed publication paths.
#[cfg(not(feature = "live-ui"))]
fn publish_slots<T: PartialEq>(
    ui: &mut Ironwood,
    slots: &xrack_runtime::VecModel<T>,
    current: fn(&Ironwood) -> xrack_runtime::VecModel<T>,
    bind: fn(&mut Ironwood, xrack_runtime::VecModel<T>),
    mut next: Vec<T>,
) {
    let previous = slots.len();
    for i in (next.len()..previous).rev() {
        slots.remove(i);
    }
    let shared = previous.min(next.len());
    slots.set_sorted_rows(next.drain(..shared).enumerate().collect());
    for value in next {
        slots.push(value);
    }
    if current(ui) != *slots {
        bind(ui, slots.clone());
    }
}

#[derive(Default)]
struct PublishedFigures {
    #[cfg(not(feature = "live-ui"))]
    trails: xrack_runtime::VecModel<ironwood_ui::Trail>,
    #[cfg(not(feature = "live-ui"))]
    effects: xrack_runtime::VecModel<Effect>,
    #[cfg(not(feature = "live-ui"))]
    sparks: xrack_runtime::VecModel<Effect>,
    #[cfg(not(feature = "live-ui"))]
    marks: xrack_runtime::VecModel<Mark>,
    props: Vec<Figure>,
    authored: std::collections::BTreeMap<xrack_ecs::Entity, xrack_game::presentation::AuthoredPose>,
    motion: Motion,
    selection: Option<(Vec<xrack_ecs::Entity>, Option<Kind>, usize, usize)>,
    sample_phase: f64,
    ready_phase: Option<f64>,
    #[cfg(not(feature = "live-ui"))]
    projection: xrack_game::presentation::SceneRows<Figure>,
    #[cfg(not(feature = "live-ui"))]
    order: Option<xrack_game::presentation::SceneOrder>,
}
impl PublishedFigures {
    fn publish(
        &mut self,
        ui: &mut Ironwood,
        ids: Vec<xrack_ecs::Entity>,
        rows: Vec<Figure>,
        tick: u32,
    ) {
        if ui.get_smooth_motion() {
            // A selection or order within the same simulation tick must
            // not rewind the render pose to the start of that tick.
            let phase = if self.motion.tick == Some(tick) {
                self.sample_phase
            } else {
                // The final step can directly publish the pose that the
                // following animation callback will sample on this frame.
                self.ready_phase
                    .or_else(xrack_runtime::current_step_interpolation)
                    .unwrap_or(0.)
            };
            // Both clocks are permanent root children. The companion callback
            // samples these same poses without reading the intermediate layout.
            xrack_runtime::coalesce_frame_presentation();
            #[cfg(not(feature = "live-ui"))]
            let stable = self.motion.tick.is_some()
                && self.motion.ids == ids
                && ui.model_figures() == self.projection.model();
            self.motion.advance(ids, rows, tick);
            #[cfg(not(feature = "live-ui"))]
            if stable && self.patch(ui, phase, &self.motion.changed) {
                self.sample_phase = phase;
                self.publish_tracks();
                return;
            }
            self.sample_full(ui, phase);
        } else {
            self.motion = Motion::default();
            self.write(ui, ids, rows);
        }
    }

    fn sample(&mut self, ui: &mut Ironwood, alpha: f64) {
        #[cfg(not(feature = "live-ui"))]
        if ui.model_figures() == self.projection.model()
            && self.patch(ui, alpha, &self.motion.moving)
        {
            self.sample_phase = alpha;
            self.publish_tracks();
            return;
        }
        self.sample_full(ui, alpha);
    }

    #[cfg(not(feature = "live-ui"))]
    fn patch(&self, ui: &mut Ironwood, alpha: f64, indices: &[usize]) -> bool {
        let (Some(tick), Some(order)) = (self.motion.tick, self.order.as_ref()) else {
            return false;
        };
        let motion = &self.motion;
        let projection = &self.projection;
        if projection
            .update_slots(order, indices, |i| motion.row(i, alpha))
            .is_err()
        {
            return false;
        }
        let flying = motion
            .flight
            .iter()
            .map(|&i| motion.row(i, alpha))
            .collect();
        publish_rows(ui, true, Ironwood::get_flight, Ironwood::set_flight, flying);
        ui.set_world_time((f64::from(tick.saturating_sub(1)) + alpha) / 20.);
        true
    }

    #[cfg(not(feature = "live-ui"))]
    fn publish_tracks(&self) {
        self.projection
            .set_translation_sample(self.motion.tick.map(|_| xrack_runtime::TranslationSample {
                endpoints: self.motion.endpoints.clone(),
                fraction: self.sample_phase,
            }));
    }

    fn sample_full(&mut self, ui: &mut Ironwood, alpha: f64) {
        let Some(tick) = self.motion.tick else { return };
        self.sample_phase = alpha;
        let rows = self.motion.sample(alpha);
        publish_rows(
            ui,
            true,
            Ironwood::get_flight,
            Ironwood::set_flight,
            rows.iter()
                .filter(|f| f.kind == Kind::Kite as i64)
                .cloned()
                .collect(),
        );
        ui.set_world_time((f64::from(tick.saturating_sub(1)) + alpha) / 20.);
        self.write(ui, self.motion.ids.clone(), rows);
    }

    fn write(&mut self, ui: &mut Ironwood, ids: Vec<xrack_ecs::Entity>, rows: Vec<Figure>) {
        #[cfg(not(feature = "live-ui"))]
        {
            if let Err(message) = self.projection.update(ids, rows) {
                ui.set_hint(message);
                return;
            }
            self.publish_tracks();
            self.order = Some(self.projection.order());
            let model = self.projection.model();
            if ui.model_figures() != model {
                ui.bind_model_figures(model);
            }
        }
        #[cfg(feature = "live-ui")]
        {
            let _ = ids;
            if ui.get_figures() != rows {
                ui.set_figures(rows);
            }
        }
    }
}
// Keep interpolation local to the display model. New entities, switches
// of prefab, teleports and nonconsecutive ticks always snap to the new pose.
#[derive(Default)]
struct Motion {
    tick: Option<u32>,
    ids: Vec<xrack_ecs::Entity>,
    start: Vec<Pose>,
    #[cfg(not(feature = "live-ui"))]
    endpoints: std::sync::Arc<[[[f64; 3]; 2]]>,
    target: Vec<Figure>,
    #[cfg(not(feature = "live-ui"))]
    moving: Vec<usize>,
    #[cfg(not(feature = "live-ui"))]
    changed: Vec<usize>,
    #[cfg(not(feature = "live-ui"))]
    flight: Vec<usize>,
}
#[derive(Copy, Clone, PartialEq)]
struct Pose {
    x: f64,
    z: f64,
    altitude: f64,
    yaw: f64,
    phase: f64,
}
impl From<&Figure> for Pose {
    fn from(row: &Figure) -> Self {
        Self {
            x: row.x,
            z: row.z,
            altitude: row.altitude,
            yaw: row.yaw,
            phase: row.phase,
        }
    }
}
impl Motion {
    fn advance(&mut self, ids: Vec<xrack_ecs::Entity>, rows: Vec<Figure>, tick: u32) {
        let old = (self.ids != ids).then(|| {
            self.ids
                .iter()
                .copied()
                .enumerate()
                .map(|(i, k)| (k, i))
                .collect::<std::collections::HashMap<_, _>>()
        });
        let next = self.tick.is_some_and(|t| t.checked_add(1) == Some(tick));
        let same = self.tick == Some(tick);
        let mut start = Vec::with_capacity(rows.len());
        for (i, (id, row)) in ids.iter().zip(&rows).enumerate() {
            let mut a = Pose::from(row);
            if (next || same)
                && let Some(index) = old.as_ref().map_or(Some(i), |map| map.get(id).copied())
            {
                let last = &self.target[index];
                if last.kind == row.kind
                    && (last.x - row.x).hypot(last.z - row.z) < 1.25
                    && (last.altitude - row.altitude).abs() < 1.25
                {
                    a = if next {
                        Pose::from(last)
                    } else {
                        self.start[index]
                    };
                    if row.clip != last.clip || row.phase < a.phase || row.phase - a.phase > 0.25 {
                        a.phase = row.phase;
                    }
                }
            }
            start.push(a);
        }
        *self = Self {
            tick: Some(tick),
            ids,
            #[cfg(not(feature = "live-ui"))]
            changed: if old.is_some() {
                Vec::new()
            } else {
                // Include rows settling after their previous moving interval,
                // even when the new fixed-step target did not change.
                rows.iter()
                    .enumerate()
                    .filter_map(|(i, b)| {
                        (self.target[i] != *b
                            || self.start[i] != Pose::from(b)
                            || start[i] != Pose::from(b))
                        .then_some(i)
                    })
                    .collect()
            },
            #[cfg(not(feature = "live-ui"))]
            moving: start
                .iter()
                .zip(&rows)
                .enumerate()
                .filter_map(|(i, (a, b))| (*a != Pose::from(b)).then_some(i))
                .collect(),
            #[cfg(not(feature = "live-ui"))]
            flight: rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| (r.kind == Kind::Kite as i64).then_some(i))
                .collect(),
            #[cfg(not(feature = "live-ui"))]
            endpoints: start
                .iter()
                .zip(&rows)
                .map(|(a, b)| {
                    let offset = if b.kind == 27 { b.size * 0.20 } else { 0. };
                    [
                        [a.x, a.altitude + offset, a.z],
                        [b.x, b.altitude + offset, b.z],
                    ]
                })
                .collect(),
            start,
            target: rows,
        };
    }
    fn sample(&self, t: f64) -> Vec<Figure> {
        (0..self.target.len()).map(|i| self.row(i, t)).collect()
    }
    fn row(&self, index: usize, t: f64) -> Figure {
        let mut row = self.target[index].clone();
        let a = self.start[index];
        let mix = |x: f64, y: f64| x + (y - x) * t;
        row.x = mix(a.x, row.x);
        row.z = mix(a.z, row.z);
        row.altitude = mix(a.altitude, row.altitude);
        row.phase = mix(a.phase, row.phase);
        if a.yaw != row.yaw {
            row.yaw = a.yaw + ((row.yaw - a.yaw + 180.).rem_euclid(360.) - 180.) * t;
        }
        row
    }
}
#[derive(Default)]
struct Landscape {
    river_ready: bool,
    map: vision::MapCache,
    terrain: Option<std::sync::Arc<xrack_game::terrain::Terrain>>,
    cells: Option<TerrainStream<Vec<Figure>>>,
    #[cfg(not(feature = "live-ui"))]
    props: xrack_game::presentation::SceneRows<Figure, (i64, i64, u8, usize)>,
    view: Option<(Pos, f64)>,
}
impl Landscape {
    fn update(&mut self, game: &Battle, ui: &mut Ironwood) {
        if !ui.get_wing_mesh().is_loaded() {
            match atlas::wing_mesh() {
                Ok(mesh) => ui.set_wing_mesh(mesh),
                Err(error) => {
                    ui.set_hint(error.to_string());
                    return;
                }
            }
        }
        let current = &game.surface.0;
        let same = match (&self.terrain, current) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same || !self.river_ready {
            let river = match atlas::river(current.as_deref()) {
                Ok(asset) => asset,
                Err(error) => {
                    ui.set_hint(error.to_string());
                    return;
                }
            };
            let asset = match current.as_deref().map(atlas::mesh).transpose() {
                Ok(asset) => asset,
                Err(error) => {
                    ui.set_hint(error.to_string());
                    return;
                }
            };
            ui.set_has_river(river.is_loaded());
            ui.set_river_mesh(river);
            self.river_ready = true;
            ui.set_custom_ground(asset.is_some());
            ui.set_ground_mesh(asset.unwrap_or_default());
            self.terrain.clone_from(current);
            self.cells = None;
            #[cfg(not(feature = "live-ui"))]
            {
                self.props = Default::default();
            }
            self.view = None;
        }
        if let Some((veil, map)) = self.map.update(&game.blue.vision) {
            ui.set_veil(veil);
            ui.set_mini(map);
        }
        let view = (game.pan, game.zoom);
        if self.view == Some(view) {
            return;
        }
        let mut keys = Vec::new();
        let cell = |coord: f64| (coord / CELL_SIZE).floor() as i64;
        let half_width = 14.3 / game.zoom + 1.5;
        let half_depth = 8. / game.zoom + 2.;
        for z in cell(game.pan.1 - half_depth)..=cell(game.pan.1 + half_depth) {
            for x in cell(game.pan.0 - half_width)..=cell(game.pan.0 + half_width) {
                keys.push(TerrainCell { x, z, lod: 0 });
            }
        }
        let cells = self
            .cells
            .get_or_insert_with(|| TerrainStream::new(128 * 1024));
        match cells.update(&keys, keys.len(), |cell| {
            let props = scenery(cell, &game.surface);
            let bytes = std::mem::size_of::<Vec<Figure>>()
                + props.capacity() * std::mem::size_of::<Figure>();
            Ok((props, bytes))
        }) {
            Ok(changed) => {
                self.view = Some(view);
                if changed {
                    let rows = cells.cells().flat_map(|(_, v)| v.iter().cloned()).collect();
                    #[cfg(feature = "live-ui")]
                    ui.set_scenery(rows);
                    #[cfg(not(feature = "live-ui"))]
                    {
                        let ids = cells
                            .cells()
                            .flat_map(|(cell, v)| {
                                (0..v.len()).map(move |slot| (cell.x, cell.z, cell.lod, slot))
                            })
                            .collect();
                        if let Err(reason) = self.props.update(ids, rows) {
                            self.view = None;
                            ui.set_hint(reason);
                            return;
                        }
                        let model = self.props.model();
                        if ui.model_scenery() != model {
                            ui.bind_model_scenery(model);
                        }
                    }
                }
            }
            Err(message) => ui.set_hint(message),
        }
    }
}

// Static placement is independent of the match. Only height and the
// terrain mask depend on the current map. Keep the original insertion
// order inside each cell so the (cell, slot) keys survive camera cuts.
#[derive(Clone, Copy)]
struct Prop {
    kind: i64,
    x: f64,
    z: f64,
    size: f64,
    yaw: f64,
}
type Scenery = std::collections::BTreeMap<(i64, i64), Vec<Prop>>;

fn placements() -> Scenery {
    let mut by_cell = Scenery::new();
    let mut add = |kind, x: f64, z: f64, size, yaw| {
        let key = (
            (x / CELL_SIZE).floor() as i64,
            (z / CELL_SIZE).floor() as i64,
        );
        by_cell.entry(key).or_default().push(Prop {
            kind,
            x,
            z,
            size,
            yaw,
        });
    };
    for i in 0..44 {
        let f = i as f64;
        let x = f * 1.42 - 30.5;
        add(
            12,
            x,
            -19.2 + f.sin() * 0.45,
            1.35 + 0.22 * f.cos(),
            f * 41.,
        );
        add(
            10 + i % 2,
            x,
            -17.9 + f.cos() * 0.38,
            1.25 + 0.44 * f.sin(),
            f * 76.,
        );
        add(
            10 + i % 2,
            x,
            18. + f.sin() * 0.40,
            1.42 + 0.46 * f.cos(),
            f * 65.,
        );
    }
    for j in 0..32 {
        let f = j as f64;
        for sign in [-1., 1.] {
            add(
                10 + j % 2,
                sign * (29.8 + 0.22 * f.cos()),
                f * 1.15 - 17.8,
                1.53 + 0.52 * f.sin(),
                f * 77.,
            );
        }
    }
    // Distant trees stand outside the navigation grid. Vary length and
    // spacing of each copse to break up the straight map edges.
    for i in 0..84 {
        let t = i as f64;
        let a = 1.86 * t;
        let x = (t - 41.5) * 0.74;
        for side in [-1., 1.] {
            add(
                10 + i % 2,
                x + 0.45 * a.cos(),
                side * (18.35 + 0.56 * a.sin()),
                1.72 + 0.62 * (7.74 * t + side).cos(),
                t * 73.,
            );
        }
    }
    for (x, z) in [
        (-18.7, 4.2),
        (-11.3, -4.8),
        (9., 3.9),
        (17.6, 2.),
        (-18.7, -2.5),
        (15.6, -5.2),
        (-20.35, 0.),
        (-22.6, -2.2),
        (-17.7, -3.4),
        (10., -11.75),
        (-10., -12.),
        (-5., -8.),
        (-11.5, 10.),
        (11., 12.),
    ] {
        for i in 0..7 {
            let t = f64::from(i) * 2.4;
            add(
                13,
                x + t.cos() * (0.72 + 0.05 * f64::from(i)),
                z + t.sin() * 0.7,
                0.75 + 0.5 * t.sin(),
                t * 62.,
            );
        }
    }
    by_cell
}

fn scenery(cell: TerrainCell, surface: &terrain::Ground) -> Vec<Figure> {
    static CELLS: std::sync::OnceLock<Scenery> = std::sync::OnceLock::new();
    let Some(rows) = CELLS.get_or_init(placements).get(&(cell.x, cell.z)) else {
        return Vec::new();
    };
    rows.iter()
        .filter(|p| surface.0.is_none() || surface.land(Pos(p.x, p.z), 0.))
        .map(
            |&Prop {
                 kind,
                 x,
                 z,
                 size,
                 yaw,
             }| {
                Figure {
                    kind,
                    x,
                    z,
                    altitude: surface.height(Pos(x, z)),
                    size,
                    yaw,
                    clip: String::new(),
                    phase: 0.,
                    radius: 0.,
                    health: 0.,
                    height: 0.,
                    chosen: false,
                    enemy: false,
                    flash: false,
                    warded: false,
                    chilled: false,
                    inspired: false,
                    ..Default::default()
                }
            },
        )
        .collect()
}

impl Battle {
    fn order_position(&self, order: Order) -> Option<Pos> {
        match order {
            Order::Move(p) | Order::AttackMove(p) | Order::Patrol(_, p) => Some(p),
            Order::Focus(id) | Order::Harvest(id) | Order::Build(id) | Order::Follow(id) => {
                let p = *self.world.get::<Pos>(id)?;
                (!matches!(order, Order::Focus(_)) || self.blue.vision.sees(p)).then_some(p)
            }
            Order::Loot(id) => self.wilds.drops.iter().find(|d| d.id == id).map(|d| d.pos),
            Order::Idle | Order::Halt | Order::Hold => None,
        }
    }

    fn draw_orders(&self, ui: &mut Ironwood) {
        let mut guides = Vec::new();
        let mut note = String::new();
        let focus = self.focused();
        let lead = self
            .picked
            .iter()
            .filter_map(|&id| {
                Some((
                    self.unit(id)?,
                    *self.world.get::<Pos>(id)?,
                    self.world.get::<routing::Route>(id)?,
                ))
            })
            .max_by_key(|(unit, _, _)| (Some(unit.kind) == focus, unit.orders.len()));
        if let Some((unit, mut from, route)) = lead {
            let mut budget = 60;
            for (i, order) in std::iter::once(&unit.order).chain(&unit.orders).enumerate() {
                let Some(dest) = self.order_position(*order) else {
                    continue;
                };
                let hostile = matches!(order, Order::AttackMove(_) | Order::Focus(_));
                let route = route.waypoints().take_while(|_| {
                    !unit.reset_route && {
                        i == 0 && matches!(order, Order::Move(_) | Order::AttackMove(_))
                    }
                });
                for goal in route.chain(std::iter::once(dest)) {
                    let count = (from.dist(goal) * self.zoom * 3.).ceil() as usize;
                    for j in 1..count.min(budget + 1) {
                        let t = j as f64 / count as f64;
                        let Pos(x, y) = self.screen(Pos(
                            from.0 + (goal.0 - from.0) * t,
                            from.1 + (goal.1 - from.1) * t,
                        ));
                        if (0.0..1280.).contains(&x) && (49.0..544.).contains(&y) {
                            guides.push(Guide {
                                x,
                                y,
                                label: String::new(),
                                hostile,
                            });
                        }
                        budget -= 1;
                    }
                    from = goal;
                }
                let Pos(x, y) = self.screen(dest);
                let label = if i > 0 {
                    i.to_string()
                } else if hostile {
                    "×".into()
                } else {
                    "◆".into()
                };
                guides.push(Guide {
                    x,
                    y,
                    label,
                    hostile,
                });
            }
            if !unit.orders.is_empty() {
                note = format!(
                    "Queue  {} / 16    ·    Backspace cancels last    S Stop",
                    unit.orders.len()
                );
            }
        }
        publish_rows(ui, true, Ironwood::get_guides, Ironwood::set_guides, guides);
        ui.set_queue_note(note);
        let aim = self.ground(Pos(ui.get_aim_x(), ui.get_aim_y()));
        let reason = if self.blast {
            self.spell_error(aim)
        } else {
            self.pending.and_then(|kind| self.build_error(kind, aim))
        };
        ui.set_aim_error(reason.unwrap_or_default().into());
    }

    fn draw_roster(&self, ui: &mut Ironwood, producer: Option<&battle::Unit>, same_owner: bool) {
        use orders::PAGE_SIZE;
        let focus = self.focused();
        let pages = self.picked.len().div_ceil(PAGE_SIZE);
        let page = self.roster_page.min(pages.saturating_sub(1));
        ui.set_roster_page(if pages > 1 {
            format!("Units   {} / {}   ›", page + 1, pages)
        } else {
            String::new()
        });
        publish_rows(
            ui,
            same_owner,
            Ironwood::get_roster,
            Ironwood::set_roster,
            self.picked
                .iter()
                .enumerate()
                .skip(page * PAGE_SIZE)
                .take(if self.picked.len() > 1 { PAGE_SIZE } else { 0 })
                .filter_map(|(i, &id)| {
                    let u = self.unit(id)?;
                    Some(UnitSlot {
                        idx: i as i64,
                        slot: (i % PAGE_SIZE) as i64,
                        kind: u.kind as i64,
                        title: format!("{}    {} / {}", u.kind.name(), u.hp, u.kind.max_hp()),
                        ratio: f64::from(u.hp) / f64::from(u.kind.max_hp()),
                        chosen: Some(u.kind) == focus,
                    })
                })
                .collect(),
        );
        publish_rows(
            ui,
            same_owner,
            Ironwood::get_recruits,
            Ironwood::set_recruits,
            producer
                .into_iter()
                .flat_map(|u| u.queue.iter())
                .enumerate()
                .map(|(i, &(kind, t))| {
                    let (wood, gold) = kind.cost();
                    UnitSlot {
                        idx: i as i64,
                        slot: i as i64,
                        kind: kind as i64,
                        title: format!(
                            "{}  ·  {}s   {} Gold   {} wood",
                            kind.name(),
                            t.div_ceil(20),
                            gold,
                            wood
                        ),
                        ratio: 1. - f64::from(t) / f64::from(self.training_ticks(kind)),
                        chosen: i == 0,
                    }
                })
                .collect(),
        );
    }

    fn publish_profile(&self, ui: &mut Ironwood) {
        let samples = self.simulation.timings();
        let peak = samples
            .iter()
            .map(|s| s.elapsed.as_secs_f64())
            .fold(0.0, f64::max)
            .max(0.0000001);
        let measured = samples.iter().map(|s| s.elapsed.as_secs_f64()).sum::<f64>() * 1e6;
        ui.set_system_summary(if samples.is_empty() {
            "Waiting for next step".into()
        } else {
            format!(
                "Tick {}   ·   {} entities   ·   System total {:.1} μs",
                self.tick,
                self.world.len(),
                measured
            )
        });
        ui.set_system_lines(
            samples
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let inputs = self.simulation.dependencies(s.name).unwrap_or_default();
                    SystemLine {
                        slot: i as i64,
                        phase: format!(
                            "{}  {:02}",
                            if s.stage == xrack_ecs::Stage::PreUpdate {
                                "Pre-update"
                            } else {
                                "Update"
                            },
                            s.wave + 1
                        ),
                        label: s.name.into(),
                        needs: if inputs.is_empty() {
                            "—".into()
                        } else {
                            inputs.join(" + ")
                        },
                        count: s.rows.map_or_else(|| "—".into(), |n| n.to_string()),
                        queued: s.commands as i64,
                        ratio: if s.skipped {
                            0.
                        } else {
                            s.elapsed.as_secs_f64() / peak
                        },
                        cost: if s.skipped {
                            "Skip".into()
                        } else {
                            format!("{:.2}", s.elapsed.as_secs_f64() * 1e6)
                        },
                    }
                })
                .collect(),
        );
    }

    fn draw_treasures(&self, ui: &mut Ironwood) {
        publish_rows(
            ui,
            true,
            Ironwood::get_treasures,
            Ironwood::set_treasures,
            self.wilds
                .drops
                .iter()
                .filter(|d| d.known || self.blue.vision.sees(d.pos))
                .map(|d| Treasure {
                    x: d.pos.0,
                    z: d.pos.1,
                    altitude: self.surface.height(d.pos),
                    center: self.screen(d.pos).0,
                    top: self.screen(d.pos).1 + 11.,
                    serial: i64::from(d.id),
                    tier: i64::from(d.item.tier),
                    name: d.item.relic.name().into(),
                    icon: d.item.relic as i64,
                })
                .collect(),
        );
    }

    fn draw_rally(&self, ui: &mut Ironwood, primary: Option<&battle::Unit>) {
        let rally = primary
            .and_then(|u| self.order_position(u.rally?))
            .map(|p| self.screen(p))
            .unwrap_or(Pos(-500., -500.));
        ui.set_rally_x(rally.0);
        ui.set_rally_y(rally.1);
    }

    fn draw_ping(&self, ui: &mut Ironwood) {
        let ping = self
            .marker
            .filter(|(_, end)| *end > self.tick)
            .map(|(p, _)| self.screen(p))
            .unwrap_or(Pos(-100., -100.));
        ui.set_beacon_x(ping.0);
        ui.set_beacon_y(ping.1);
    }

    // Panning changes the projection, not the simulation snapshot. Native
    // hit testing and HUD overlays still need the same updated coordinates.
    fn draw_view(&self, ui: &mut Ironwood) {
        self.draw_orders(ui);
        ui.set_pan_x(self.pan.0);
        ui.set_pan_z(self.pan.1);
        ui.set_zoom(self.zoom);
        self.draw_treasures(ui);
        let focus = self.focused();
        let mut selected = self.picked.iter().filter_map(|&id| self.unit(id));
        let primary = selected
            .clone()
            .find(|u| Some(u.kind) == focus)
            .or_else(|| selected.next());
        self.draw_rally(ui, primary);
        self.draw_ping(ui);
        ui.set_hint(self.hint.clone());
    }

    fn draw(&self, ui: &mut Ironwood) {
        self.draw_updates(ui, None);
    }
    fn draw_updates(&self, ui: &mut Ironwood, mut published: Option<&mut PublishedFigures>) {
        let same_owner = published.as_deref_mut().is_some_and(|state| {
            let next = (
                self.picked.clone(),
                self.focus,
                self.active,
                self.roster_page,
            );
            if state.selection.as_ref() == Some(&next) {
                true
            } else {
                state.selection = Some(next);
                false
            }
        });
        ui.set_realms(self.expanded);
        ui.set_keep_tier(self.blue.realm.tier.into());
        ui.set_foe_tier(self.red.realm.tier.into());
        let can_hire = self.expedition && self.training.open && self.near_caravan();
        ui.set_can_hire(can_hire && self.hire_block().is_none());
        ui.set_hire_note(if can_hire {
            let label = if self.blue.hire_cd > 0 {
                format!("Restock {}s", self.blue.hire_cd.div_ceil(20))
            } else {
                self.hire_block().unwrap_or("95 Gold").into()
            };
            format!(
                "Hire {}    ·    {label}",
                self.blue.realm.house.mercenary().name()
            )
        } else {
            String::new()
        });
        if let Some(a) = self.latest_alert() {
            let name = a.kind.name().split(" · ").last().unwrap_or(a.kind.name());
            ui.set_alarm(format!(
                "◆   {}{}",
                name,
                if a.urgent { "Critical" } else { "Under attack" }
            ));
            ui.set_alarm_x(a.at.0);
            ui.set_alarm_z(a.at.1);
            ui.set_alarm_size(5. + f64::from((self.tick - a.tick) % 20) * 0.67);
        } else {
            ui.set_alarm(String::new());
        }
        ui.set_duel(self.multiplayer);
        ui.set_seat(
            if self.local == skirmish::Side::West {
                "In battle · West keep"
            } else {
                "In battle · East keep"
            }
            .into(),
        );
        let [own, other] = if self.setup {
            self.lineup
        } else {
            self.house_pair()
        };
        ui.set_own_house(own.name().into());
        ui.set_other_house(other.name().into());
        ui.set_own_trait(format!("Allies   {}", own.summary()));
        ui.set_other_trait(format!("Opponent   {}", other.summary()));
        let realm = &self.blue.realm;
        ui.set_stronghold(if realm.building > 0 {
            format!(
                "{}   ·   Upgrading  {}s",
                own.name(),
                realm.building.div_ceil(20)
            )
        } else {
            format!(
                "{}    ·    {}  Lv.{}",
                own.name(),
                realm.tier_name(),
                realm.tier
            )
        });
        ui.set_chapter(if self.plan().is_empty() {
            String::new()
        } else {
            self.chapter()
        });
        self.draw_orders(ui);
        ui.set_darkness(self.night());
        ui.set_season(
            match self.tick % 3600 {
                1200..1600 => "dusk",
                1600..2600 => "night",
                2600..3000 => "dawn",
                _ => "day",
            }
            .into(),
        );
        ui.set_cue(if self.horn && !self.multiplayer {
            3
        } else if self
            .fallen
            .iter()
            .any(|f| f.age <= 1 && (!self.multiplayer || self.blue.vision.sees(f.pos)))
        {
            2
        } else if self.numbers.iter().any(|n| {
            n.age == 0 && n.amount < 0 && (!self.multiplayer || self.blue.vision.sees(n.pos))
        }) {
            1
        } else {
            0
        });
        publish_rows(
            ui,
            true,
            Ironwood::get_fallen,
            Ironwood::set_fallen,
            self.fallen
                .iter()
                .filter(|f| self.blue.vision.sees(f.pos))
                .map(|f| {
                    let t = (f64::from(f.age) / 9.).min(1.);
                    let sink = f64::from(f.age.saturating_sub(10)) / 8.;
                    Remnant {
                        kind: f.kind.base() as i64,
                        x: f.pos.0,
                        z: f.pos.1,
                        yaw: f.yaw,
                        size: f.kind.size(),
                        floor: self.surface.height(f.pos) + 0.16 * t - 0.72 * sink * sink,
                        tilt: -86. * t * t,
                    }
                })
                .collect(),
        );
        // Keep all setup markers on the selected starting layout. The active
        // match may be using a custom map with relocated sites and camps.
        let preview = self
            .setup
            .then(|| Battle::from_layout(0, self.choice.0, Bot::Passive, self.scenario.clone()));
        let layout = preview.as_ref().unwrap_or(self);
        if self.setup && (!ui.get_setup() || ui.get_arena_choice() != self.choice.0 as i64) {
            ui.set_briefing(layout.blue.vision.briefing(&layout.bodies()));
        }
        ui.set_setup(self.setup);
        ui.set_arena_choice(self.choice.0 as i64);
        ui.set_bot_choice(self.choice.1 as i64);
        ui.set_paused(self.paused);
        ui.set_result(self.result.into());
        ui.set_debug(self.debug);
        ui.set_pan_x(self.pan.0);
        ui.set_pan_z(self.pan.1);
        ui.set_zoom(self.zoom);
        ui.set_ground_px(orders::DEPTH);
        ui.set_height_px(orders::HEIGHT);
        ui.set_map_scale(230. / (2. * frontier::HALF_X));
        ui.set_expedition(format!(
            "Explore {}%  ·  Outpost {}/{}  N",
            self.blue.vision.percent,
            self.sites.iter().filter(|s| s.claimed()).count(),
            self.sites.len()
        ));
        publish_rows(
            ui,
            true,
            Ironwood::get_sites,
            Ironwood::set_sites,
            layout
                .sites
                .iter()
                .map(|s| Landmark {
                    x: s.pos.0,
                    z: s.pos.1,
                    altitude: self.surface.height(s.pos),
                    kind: s.place as i64,
                    known: s.known,
                    claimed: s.claimed(),
                    rival: s.last_seen == Some(skirmish::Side::East),
                    progress: if s.claimed() {
                        1.
                    } else if s.control.capturing == Some(skirmish::Side::West) {
                        f64::from(s.control.held) / f64::from(frontier::Site::CAPTURE)
                    } else {
                        0.
                    },
                    label: s.name.into(),
                })
                .collect(),
        );
        ui.set_hunt(format!(
            "Camp {}/8    C",
            self.wilds.camps.iter().filter(|c| c.seen_cleared).count()
        ));
        publish_rows(
            ui,
            true,
            Ironwood::get_camps,
            Ironwood::set_camps,
            layout
                .wilds
                .camps
                .iter()
                .map(|c| CampView {
                    x: c.pos.0,
                    z: c.pos.1,
                    altitude: self.surface.height(c.pos),
                    tier: i64::from(c.tier),
                    known: c.known,
                    cleared: c.seen_cleared,
                    label: format!(
                        "{} · {}",
                        c.name,
                        if c.dormant && self.blue.vision.sees(c.pos) {
                            "Dormant".into()
                        } else {
                            format!("{} levels", c.tier + 1)
                        }
                    ),
                })
                .collect(),
        );
        publish_rows(
            ui,
            same_owner,
            Ironwood::get_pack,
            Ironwood::set_pack,
            self.profile()
                .bag
                .iter()
                .enumerate()
                .map(|(i, item)| PackSlot {
                    index: i as i64,
                    icon: item.map_or(-1, |v| v.relic as i64),
                    tier: item.map_or(0, |v| i64::from(v.tier)),
                    hint: item.map_or_else(
                        || format!("{} Inventory  ·  Space", self.hero_name()),
                        |v| {
                            let cd = match v.relic {
                                wilds::Relic::Veil => self.profile().item_cd[0],
                                wilds::Relic::Bell => self.profile().item_cd[1],
                                _ => 0,
                            };
                            let pair = self.expedition
                                && self.profile().count(wilds::Relic::Veil) > 0
                                && self.profile().count(wilds::Relic::Bell) > 0;
                            if cd > 0 {
                                format!("{}  ·  Cooldown {} s", v.relic.name(), cd.div_ceil(20))
                            } else {
                                let effect = match v.relic {
                                    wilds::Relic::Veil if pair => "Resonance · Shield 95",
                                    wilds::Relic::Bell if pair => {
                                        "Resonance · Group heal 50 and cleanse"
                                    }
                                    r => r.effect(),
                                };
                                format!("{}  ·  {}", v.relic.name(), effect)
                            }
                        },
                    ),
                })
                .collect(),
        );
        self.draw_treasures(ui);
        ui.set_altitude_label(
            self.hero()
                .filter(|h| self.picked.contains(&h.id) && self.focused() == Some(h.kind))
                .map_or_else(String::new, |h| {
                    let height = self.surface.height(h.pos);
                    format!(
                        "{}   Vision {:.1}   Mitigation {}",
                        if height > 1. {
                            "High ground"
                        } else if height > 0.1 {
                            "Slope"
                        } else {
                            "Plains"
                        },
                        ((if self.active == 2 { 10. } else { 8.8 })
                            + self.sight_bonus(skirmish::Side::West, self.active) as f64)
                            * (1. - 0.27 * self.night())
                            + height * 0.8,
                        self.hero_armor(skirmish::Side::West, self.active)
                    )
                }),
        );
        ui.set_timer(format!(
            "{:02}:{:02}",
            self.tick / 1200,
            self.tick / 20 % 60
        ));
        let count = self.population() + self.reserved();
        let cap = self.capacity();
        ui.set_treasury(format!("{count} / {cap}"));
        ui.set_timber(i64::from(self.blue.stock));
        ui.set_gold(i64::from(self.blue.gold));
        let interpolating = published.is_some() && ui.get_smooth_motion();
        if !interpolating {
            ui.set_world_time(self.tick as f64 / 20.);
        }
        ui.set_hint(self.hint.clone());
        ui.set_raid(format!(
            "{}  ·  {}",
            self.arena.name(),
            if self.multiplayer {
                "Duo"
            } else {
                self.bot.name()
            }
        ));
        ui.set_modern(!self.classic);
        ui.set_journal(self.journal);
        ui.set_idle_count(self.idle_count() as i64);
        let m = &self.blue.missions;
        ui.set_income(m.income.into());
        ui.set_contracts(format!("Cart deliveries    {} / 4    ·    +30 gold\nClear camps    {} / 2    ·    +35 wood\nHold outpost    {} / 10 s    ·    +45 gold",
            m.deliveries.progress(),m.camps.progress(),m.control.progress()/20));
        ui.set_target(
            if self.local == skirmish::Side::West {
                "Take east keep"
            } else {
                "Take west keep"
            }
            .into(),
        );
        ui.set_mode(
            if self.blast {
                "q"
            } else if self.assault {
                "a"
            } else if self.intent != commands::Intent::Normal {
                "target"
            } else {
                match self.pending {
                    Some(Kind::Hall) => "b",
                    Some(Kind::Tower) => "t",
                    Some(Kind::Cabin) => "f",
                    Some(Kind::Altar) => "l",
                    _ => "",
                }
            }
            .into(),
        );
        ui.set_cursor_radius(if self.blast {
            self.spell_radius(self.active)
        } else {
            self.pending.map_or(0., Kind::radius)
        });
        ui.set_council(self.training.open);
        ui.set_selling(self.training.selling);
        ui.set_market(self.market_open());
        let focus = self.focused();
        let hero_selected = focus.is_some_and(|k| k.hero_index().is_some());
        ui.set_hero_selected(hero_selected);
        let states = self
            .picked
            .iter()
            .filter_map(|&id| {
                self.unit(id)
                    .filter(|u| Some(u.kind) == focus)
                    .and_then(|_| self.world.get::<Status>(id))
            })
            .collect::<Vec<_>>();
        ui.set_conditions(
            states
                .iter()
                .map(|s| s.effect_line())
                .find(|s| !s.is_empty())
                .unwrap_or_default(),
        );
        let tactic_wait = states
            .iter()
            .map(|s| s.tactic_cd)
            .min()
            .unwrap_or_default()
            .div_ceil(20);
        ui.set_frost(self.active == 1);
        ui.set_ranger_selected(self.active == 2);
        ui.set_points(i64::from(self.profile().skill_points()));
        ui.set_command_title(match self.page {
            commands::Page::Build => "Build menu".into(),
            commands::Page::Skills => format!("Skill points   {}", self.profile().skill_points()),
            commands::Page::Research => "Barracks tech".into(),
            commands::Page::Main if hero_selected => "Hero stats".into(),
            commands::Page::Main => focus.map_or("Awaiting selection", Kind::name).into(),
        });
        publish_rows(
            ui,
            same_owner,
            Ironwood::get_commands,
            Ironwood::set_commands,
            self.commands()
                .into_iter()
                .map(|c| {
                    let cooldown = match c.action {
                        commands::Action::Skill(i) if i != 2 => {
                            self.profile().cooldowns[i.min(2)].div_ceil(20)
                        }
                        commands::Action::Summon => self.profile().summon_cd.div_ceil(20),
                        commands::Action::Tactic if focus != Some(Kind::Mender) => tactic_wait,
                        _ => 0,
                    };
                    let badge = if cooldown > 0 {
                        format!("{cooldown}s")
                    } else if c.action == commands::Action::Menu(commands::Page::Skills)
                        && self.profile().skill_points() > 0
                    {
                        format!("+{}", self.profile().skill_points())
                    } else {
                        String::new()
                    };
                    CardEntry {
                        slot: c.index as i64,
                        icon: c.icon,
                        key: c.key.into(),
                        cap: if c.key == "escape" {
                            "Esc".into()
                        } else {
                            c.key.to_ascii_uppercase()
                        },
                        title: c.name.into(),
                        note: c.blocked.map_or_else(
                            || c.note.clone(),
                            |reason| format!("{reason}  ·  {}", c.note),
                        ),
                        ready: c.blocked.is_none(),
                        badge,
                    }
                })
                .collect(),
        );
        let heroes = self.bodies();
        for (i, kind) in heroes::ROLES.into_iter().enumerate() {
            let profile = &self.blue.heroes[i];
            let body = heroes.iter().find(|u| u.kind == kind);
            let hp = body.and_then(|b| self.unit(b.id)).map_or(0, |n| n.hp);
            let health = f64::from(hp) / f64::from(kind.max_hp());
            let mana = f64::from(profile.mana) / f64::from(profile.max_mana());
            let waiting = self
                .units()
                .any(|(_, unit)| unit.queue.iter().any(|(k, _)| *k == kind));
            let title = if profile.revival > 0 {
                format!(
                    "Reviving  {} s",
                    profile.revival.div_ceil(
                        if self.expanded && self.has_altar(skirmish::Side::West) {
                            40
                        } else {
                            20
                        }
                    )
                )
            } else if body.is_none() {
                if waiting {
                    "Training".into()
                } else {
                    "Not recruited".into()
                }
            } else {
                format!(
                    "F{}  {}  Lv.{}",
                    i + 1,
                    ["Warden", "Frostcaller", "Ranger"][i],
                    profile.level()
                )
            };
            if i == 0 {
                ui.set_hero(title);
                ui.set_health_one(health);
                ui.set_energy(mana);
            } else if i == 2 {
                ui.set_ranger(title);
                ui.set_health_three(health);
                ui.set_mana_three(mana);
                ui.set_has_ranger(body.is_some() || profile.revival > 0 || waiting);
            } else {
                ui.set_companion(title);
                ui.set_health_two(health);
                ui.set_mana_two(mana);
                ui.set_has_companion(
                    body.is_some() || profile.revival > 0 || self.oracle_waiting(),
                );
            }
        }
        ui.set_study_status(if let Some((study, ticks)) = self.blue.academy.project {
            if self.has_hall() {
                format!("{}  ·  {} s", study.name(), ticks.div_ceil(20))
            } else {
                "Barracks missing · Pause".into()
            }
        } else {
            format!("Forge   {}/3", self.blue.academy.forge)
        });
        let groups = self.subgroups();
        ui.set_mixed(groups.len() > 1);
        ui.set_roster_hint(if groups.len() > 1 {
            "Tab  Cycle groups".into()
        } else if hero_selected {
            format!("Skill points  {}    [ K ]", self.profile().skill_points())
        } else {
            focus.map_or("", Kind::matchup).into()
        });
        publish_rows(
            ui,
            same_owner,
            Ironwood::get_squads,
            Ironwood::set_squads,
            groups
                .iter()
                .enumerate()
                .map(|(i, &kind)| {
                    let members = self
                        .picked
                        .iter()
                        .filter_map(|&id| self.unit(id))
                        .filter(|n| n.kind == kind);
                    let count = members.count();
                    Squad {
                        idx: i as i64,
                        kind: kind as i64,
                        number: count as i64,
                        chosen: Some(kind) == focus,
                    }
                })
                .collect(),
        );
        let (a, b, c) = match focus {
            Some(k) if k.hero_index().is_some() => {
                let profile = self.profile();
                let status = self
                    .units()
                    .find(|(_, o)| o.kind == k)
                    .and_then(|(id, _)| self.world.get::<Status>(id));
                let note = match status {
                    Some(u) if u.ward_time > 0 => {
                        format!("Shield {}   {}s", u.barrier, u.ward_time.div_ceil(20))
                    }
                    Some(u) if u.inspiration > 0 => {
                        format!("War Cry   {}s", u.inspiration.div_ceil(20))
                    }
                    Some(s) if self.expanded && s.rescue > 0 => {
                        format!("Safeguard  {}s", s.rescue.div_ceil(20))
                    }
                    _ if self.expanded => "Safeguard  Ready".to_owned(),
                    _ => format!("Inventory   {} / 6", profile.bag.iter().flatten().count()),
                };
                (
                    format!("Attack range   {:.1}", k.reach()),
                    format!(
                        "Move speed   {:.2}",
                        2.3 * (1. + profile.count(wilds::Relic::Boots) as f64 * 0.15)
                            * if self.expanded {
                                self.blue.realm.speed(k)
                            } else {
                                1.
                            }
                            * status.map_or(1., |s| if s.stun > 0 || s.root > 0 {
                                0.
                            } else {
                                s.pace() * if s.chill > 0 { 0.5 } else { 1. }
                            })
                    ),
                    note,
                )
            }
            Some(Kind::Kite) => (
                "Ignores rivers and trees".into(),
                "Can attack air".into(),
                "Q   Faction ability".into(),
            ),
            Some(Kind::Hall) => (
                "Y   Research".into(),
                "L   Recruit Frostcaller".into(),
                if self.expedition {
                    format!("T   {}", self.blue.realm.house.wing().0)
                } else {
                    "J   Train linebreaker".into()
                },
            ),
            Some(Kind::Altar) => (
                "R   Ranger".into(),
                "Revival speed doubled".into(),
                "Auto defense".into(),
            ),
            Some(Kind::Keep) => (
                "W   Train worker".into(),
                "F   Set rally point".into(),
                if self.expanded {
                    "U   Upgrade keep".into()
                } else {
                    "X   Cancel production".into()
                },
            ),
            Some(Kind::Worker) => (
                "B   Build menu".into(),
                "G   Gather resources".into(),
                "Right-click a site to help build".into(),
            ),
            Some(k) if k.mobile() => (
                "A   Attack move".into(),
                "H   Hold position".into(),
                "P   Patrol route".into(),
            ),
            _ => ("1   Army".into(), "2   Worker".into(), "Home   Keep".into()),
        };
        let panel = match focus {
            Some(Kind::Worker) => [
                "Fortifications  Gold / wood",
                "Barracks   35 / 60",
                "House   10 / 35",
                "Tower   25 / 45",
            ],
            Some(Kind::Hall) if self.page == commands::Page::Research => [
                "Tech path",
                "Forge › Form up › Rebuild",
                "Rune › Spirit spring",
                "X  Cancel research",
            ],
            Some(Kind::Hall) => [
                "Train  Gold / wood",
                "Iron Guard   40 / 10",
                "Mage   60 / 20",
                "Break ranks   75 / 30",
            ],
            Some(Kind::Altar) => [
                "Star altar",
                "Active defense 4.5 cells",
                "Faster revival",
                "Ranger  140 / 55",
            ],
            Some(Kind::Keep) => [
                "Territory orders",
                "Recruit worker  25 Gold",
                "Right-click mines or trees to gather",
                "Workers can build barracks",
            ],
            Some(Kind::Tower | Kind::Cabin) | None => {
                ["Quick select", "1    Army", "2    Worker", "Home    Keep"]
            }
            _ => [
                "units types counters mode",
                "Infantry   ›   Mage",
                "Mage   ›   Heavy",
                "Heavy   ›   Infantry",
            ],
        };
        ui.set_guide_title(panel[0].into());
        ui.set_guide_a(panel[1].into());
        ui.set_guide_b(panel[2].into());
        ui.set_guide_c(panel[3].into());
        ui.set_line_one(a);
        ui.set_line_two(b);
        ui.set_line_three(c);
        let selected: Vec<_> = self
            .picked
            .iter()
            .filter_map(|&id| Some((id, self.unit(id)?)))
            .collect();
        let lead = selected
            .iter()
            .copied()
            .find(|(_, u)| Some(u.kind) == focus)
            .or_else(|| selected.first().copied());
        let primary = lead.map(|(_, unit)| unit);
        self.draw_roster(ui, primary, same_owner);
        let inspection = self.inspected_unit();
        let inspired = lead
            .and_then(|(id, _)| self.world.get::<Status>(id))
            .is_some_and(|s| s.inspiration > 0);
        self.draw_rally(ui, primary);
        ui.set_portrait(primary.map_or(-1, |u| u.kind as i64));
        ui.set_selection(match primary {
            Some(u) if selected.len() == 1 && u.kind.air() => self.blue.realm.house.wing().0.into(),
            Some(u) if selected.len() == 1 && u.kind.hero_index().is_some() => u
                .kind
                .name()
                .rsplit(" · ")
                .next()
                .unwrap_or(u.kind.name())
                .into(),
            Some(u) if selected.len() == 1 => u.kind.name().into(),
            Some(u) => format!(
                "{}  × {}",
                if self.subgroups().len() > 1 {
                    "Mixed army"
                } else {
                    u.kind.name()
                },
                selected.len()
            ),
            None => "No unit selected".into(),
        });
        let hp: i32 = selected.iter().map(|(_, u)| u.hp).sum();
        let max: i32 = selected.iter().map(|(_, u)| u.kind.max_hp()).sum();
        ui.set_hp(f64::from(hp) / f64::from(max.max(1)));
        ui.set_detail(match primary {
            Some(u) if self.debug => format!("Collision radius   {:.2}", u.radius),
            Some(u) if selected.len() == 1 && u.kind.power() > 0 => format!(
                "Health {hp}/{max}\nAttack {}",
                u.kind.power()
                    + if self.expanded {
                        realm.attack(u.kind)
                    } else {
                        0
                    }
                    + if inspired { 12 } else { 0 }
                    + if u.kind.mobile() {
                        self.blue.academy.forge * 4
                    } else {
                        0
                    }
                    + if u.kind == self.active_kind() {
                        self.profile().bonus()
                    } else {
                        0
                    }
            ),
            Some(_) => format!("Health {hp} / {max}\nForge {}", self.blue.academy.forge),
            None => "Drag to select units".into(),
        });
        let lifetime =
            lead.and_then(|(id, _)| self.world.get::<xrack_game::gameplay::Lifetime>(id));
        let (status, progress) = match primary {
            Some(_) if let Some(life) = lifetime => (
                format!("Summon remaining {} s", life.remaining().div_ceil(20)),
                0.,
            ),
            Some(u) if u.remaining > 0 => (
                format!("Building  {}%", 100 - u.remaining),
                1. - u.remaining as f64 / 100.,
            ),
            Some(u) if u.kind == Kind::Keep && realm.building > 0 => {
                let total = realm.upgrade().map_or(1, |v| v.2);
                (
                    format!("Upgrade keep  {}s  ·  U Undo", realm.building.div_ceil(20)),
                    1. - f64::from(realm.building) / f64::from(total),
                )
            }
            Some(u) if !u.queue.is_empty() => {
                let (k, t) = u.queue[0];
                (
                    format!("Train {}   ·   Queue {}", k.name(), u.queue.len()),
                    1. - t as f64 / f64::from(self.training_ticks(k)),
                )
            }
            Some(u) if u.kind == self.active_kind() => {
                let (earned, required) = self.profile().progress();
                (
                    format!("Mana {}\nXP {earned}/{required}", self.profile().mana),
                    f64::from(earned) / f64::from(required),
                )
            }
            Some(u) if u.kind == Kind::Worker && u.cargo > 0 => (
                format!(
                    "Deliver {}  {}",
                    if u.gold_cargo { "Gold" } else { "Wood" },
                    u.cargo
                ),
                1.,
            ),
            Some(u) if !u.kind.mobile() => (
                if matches!(u.kind, Kind::Hall | Kind::Keep | Kind::Altar) {
                    match u.rally {
                        Some(Order::Harvest(id))
                            if self.unit(id).is_some_and(|n| n.kind == Kind::Mine) =>
                        {
                            "Rally  ·  Auto gold"
                        }
                        Some(Order::Harvest(_)) => "Rally  ·  Auto wood",
                        Some(Order::Follow(_)) => "Rally  ·  Follow ally",
                        Some(_) => "Rally point set",
                        None => "Right-click to set rally",
                    }
                    .into()
                } else {
                    "Base defense".into()
                },
                0.,
            ),
            Some(u) => (
                format!(
                    "{}   ·   Pending {}",
                    match u.order {
                        Order::Idle => "Alert",
                        Order::Halt => "Stop",
                        Order::Hold => "Hold",
                        Order::Patrol(..) => "Patrol",
                        Order::Move(_) => "Move",
                        Order::AttackMove(_) => "Attack",
                        Order::Follow(_) => "Follow",
                        Order::Focus(_) => "Focus fire",
                        Order::Build(_) => "Building",
                        Order::Harvest(_) => "Gather",
                        Order::Loot(_) => "Collect",
                    },
                    u.orders.len()
                ),
                0.,
            ),
            None => ("Press F1 Find hero".into(), 0.),
        };
        ui.set_status(status);
        ui.set_progress(progress);
        if let Some((_, u)) = inspection {
            // Only the visible body and public type data, never the other
            // player's production queue, orders, inventory or research.
            let k = u.kind;
            ui.set_selection(k.name().into());
            ui.set_portrait(k.base() as i64);
            ui.set_hp(f64::from(u.hp) / f64::from(k.max_hp()));
            ui.set_altitude_label(
                if k.resource() {
                    "Resources"
                } else if k.neutral() {
                    "Wildlife"
                } else {
                    "Enemy"
                }
                .into(),
            );
            ui.set_detail(format!(
                "{}    {} / {}",
                if k.resource() { "Remaining" } else { "Health" },
                u.hp,
                k.max_hp()
            ));
            ui.set_status(if k.resource() {
                "Right-click to gather".into()
            } else if k.power() > 0 {
                format!("Base attack {}\nDistance {:.1}", k.power(), k.reach())
            } else {
                "No active attacks".into()
            });
            ui.set_study_status("View only · Cannot issue order".into());
        }
        self.draw_battlefield(ui, published, interpolating, inspection.map(|(id, _)| id));
    }

    fn draw_battlefield(
        &self,
        ui: &mut Ironwood,
        published: Option<&mut PublishedFigures>,
        interpolating: bool,
        inspected: Option<xrack_ecs::Entity>,
    ) {
        macro_rules! visual_rows {
            ($values:ident,$model:ident,$bind:ident,$read:ident,$write:ident) => {{
                #[cfg(not(feature = "live-ui"))]
                if let Some(state) = published.as_deref() {
                    publish_slots(
                        ui,
                        &state.$values,
                        Ironwood::$model,
                        Ironwood::$bind,
                        $values,
                    );
                } else {
                    publish_rows(ui, true, Ironwood::$read, Ironwood::$write, $values);
                }
                #[cfg(feature = "live-ui")]
                publish_rows(ui, true, Ironwood::$read, Ironwood::$write, $values);
            }};
        }
        let mut trails = Vec::with_capacity(self.bolts.len() + self.impacts.len());
        let mut effects: Vec<_> = self
            .bolts
            .iter()
            .filter_map(|bolt| {
                let t = 1. - f64::from(bolt.flight) / 7.;
                let x = bolt.from.0 + (bolt.to.0 - bolt.from.0) * t;
                let z = bolt.from.1 + (bolt.to.1 - bolt.from.1) * t;
                if !self.blue.vision.sees(Pos(x, z)) {
                    return None;
                }
                let start = self.surface.height(bolt.from)
                    + if bolt.from_air {
                        expedition::FLIGHT
                    } else {
                        0.94
                    };
                let end = self.surface.height(bolt.to)
                    + if bolt.to_air {
                        expedition::FLIGHT
                    } else {
                        0.72
                    };
                let altitude = start + (end - start) * t + 2.2 * t * (1. - t);
                trails.push(ironwood_ui::Trail {
                    x,
                    z,
                    altitude,
                    dx: bolt.to.0 - bolt.from.0,
                    dz: bolt.to.1 - bolt.from.1,
                    rise: end - start + 2.2 * (1. - 2. * t),
                    kind: bolt.style as i64,
                    enemy: bolt.enemy,
                    landed: false,
                    phase: t,
                });
                Some(Effect {
                    x,
                    altitude,
                    z,
                    radius: 0.11,
                    phase: 0.,
                    kind: i64::from(bolt.enemy),
                })
            })
            .collect();
        trails.extend(
            self.impacts
                .iter()
                .filter(|hit| self.blue.vision.sees(hit.at))
                .map(|hit| ironwood_ui::Trail {
                    x: hit.at.0,
                    z: hit.at.1,
                    altitude: self.surface.height(hit.at)
                        + if hit.aerial { expedition::FLIGHT } else { 0.72 },
                    dx: hit.at.0 - hit.from.0,
                    dz: hit.at.1 - hit.from.1,
                    rise: 0.,
                    kind: hit.style as i64,
                    enemy: hit.credit != Some(skirmish::Side::West),
                    landed: true,
                    phase: f64::from(hit.age) / 6.,
                }),
        );
        visual_rows!(
            trails,
            model_trails,
            bind_model_trails,
            get_trails,
            set_trails
        );
        effects.extend(
            self.pulses
                .iter()
                .filter(|fx| !self.multiplayer || self.blue.vision.sees(fx.at))
                .map(|fx| {
                    let phase = f64::from(fx.age) / 14.;
                    Effect {
                        x: fx.at.0,
                        z: fx.at.1,
                        altitude: self.surface.height(fx.at),
                        radius: pulse_radius(
                            phase,
                            if fx.ultimate {
                                4.8
                            } else if fx.heal {
                                3.6
                            } else {
                                fx.caster.map_or(2.4, |index| self.spell_radius(index))
                            },
                        ),
                        kind: match (fx.caster, fx.ultimate, fx.heal) {
                            (Some(0), true, _) => 9,
                            (Some(1), true, _) => 10,
                            (Some(2), true, _) => 11,
                            (Some(2), _, false) => 6,
                            (Some(1), _, true) => 7,
                            (Some(2), _, true) => 8,
                            _ if fx.frost => 4,
                            _ if fx.heal => 3,
                            _ => 2,
                        },
                        phase,
                    }
                }),
        );
        effects.extend(
            self.wilds
                .camps
                .iter()
                .filter(|c| c.windup > 0 && self.blue.vision.sees(c.warning))
                .map(|c| Effect {
                    x: c.warning.0,
                    z: c.warning.1,
                    altitude: self.surface.height(c.warning),
                    radius: 2.,
                    kind: 5,
                    phase: f64::from(c.windup) / 24.,
                }),
        );
        publish_rows(
            ui,
            true,
            Ironwood::get_spell_emitters,
            Ironwood::set_spell_emitters,
            spell_emitters(&effects, self.tick),
        );
        let mut crests = effects
            .iter()
            .filter(|fx| matches!(fx.kind,2..=4|6..=11))
            .map(spell_crest)
            .collect::<std::io::Result<Vec<_>>>();
        visual_rows!(
            effects,
            model_effects,
            bind_model_effects,
            get_effects,
            set_effects
        );
        let marks: Vec<_> = self
            .numbers
            .iter()
            .filter(|n| !self.multiplayer || self.blue.vision.sees(n.pos))
            .map(|n| Mark {
                x: n.pos.0,
                z: self.surface.depth(n.pos),
                text: format!("{:+}", n.amount),
                heal: n.amount > 0,
                phase: n.age as f64 / 16.,
            })
            .collect();
        visual_rows!(marks, model_marks, bind_model_marks, get_marks, set_marks);
        self.draw_ping(ui);
        ui.set_glow(1.1 + (self.tick as f64 * 0.23).sin() * 0.35);
        let frame = self.scene_frame();
        let unit = self.world.lookup::<battle::Unit>();
        let status = self.world.lookup::<Status>();
        let mut ids = published
            .as_ref()
            .map(|_| Vec::with_capacity(frame.rows().len()));
        let figures: Vec<Figure> = frame
            .rows()
            .iter()
            .filter_map(|row| {
                let id = row.entity;
                let pos = row.instance.transform.origin();
                let k = row.instance.prefab;
                let u = unit(id)?;
                if let Some(ids) = &mut ids {
                    ids.push(id);
                }
                let effects = status(id);
                let animation = row.animation.unwrap_or_default();
                let scale = 1. - u.remaining as f64 / 105.;
                let mut figure = Figure {
                    kind: if matches!(
                        k,
                        Kind::EastHall
                            | Kind::EastCabin
                            | Kind::Marshal
                            | Kind::Seer
                            | Kind::RedMender
                            | Kind::EastAltar
                            | Kind::Huntress
                            | Kind::Bowman
                            | Kind::EastKite
                            | Kind::Reaver
                    ) {
                        k.base() as i64
                    } else {
                        k as i64
                    },
                    x: pos.x,
                    z: pos.z,
                    altitude: pos.y
                        + if k.air() {
                            expedition::FLIGHT + (self.tick as f64 * 0.24 + pos.x).sin() * 0.11
                        } else {
                            0.
                        },
                    size: k.size()
                        * scale
                        * if k == Kind::Wood {
                            1.12 + 0.24 * (pos.x * 15.7 - pos.z * 2.71).abs().sin()
                        } else {
                            1.
                        },
                    yaw: if k.mobile() {
                        u.yaw
                    } else if k == Kind::Wood {
                        pos.x * 225. + pos.z * 147.
                    } else if k == Kind::Citadel {
                        -32.
                    } else {
                        25.
                    },
                    clip: animation.clip.into(),
                    phase: animation.seconds(std::time::Duration::from_millis(50)),
                    radius: u.radius,
                    health: f64::from(u.hp) / f64::from(k.max_hp()),
                    height: k.height() * scale,
                    chosen: self.picked.contains(&id) || inspected == Some(id),
                    enemy: k.enemy(),
                    flash: effects.is_some_and(|s| s.flash > 0),
                    warded: effects.is_some_and(|s| {
                        s.barrier > 0 || s.buffs.get(crate::tactics::Buff::Brace).is_some()
                    }),
                    chilled: effects.is_some_and(|s| s.chill > 0),
                    inspired: effects.is_some_and(|s| {
                        s.inspiration > 0
                            || s.buffs.get(crate::tactics::Buff::Haste).is_some()
                            || s.buffs.get(crate::tactics::Buff::Siege).is_some()
                    }),
                    ..Default::default()
                };
                if let Some(pose) = published.as_deref().and_then(|rows| rows.authored.get(&id)) {
                    figure.altitude += pose.translation[1];
                    if let Some([pitch, yaw, roll]) = pose.orientation {
                        figure.pitch = pitch;
                        figure.yaw = if k.enemy() { yaw + 180. } else { yaw };
                        figure.roll = roll;
                    }
                    if let Some(factor) = pose.scale {
                        figure.size *= factor;
                        figure.height *= factor;
                    }
                    if let Some(tint) = pose.tint {
                        figure.tinted = true;
                        figure.tint = tint;
                    }
                    figure.surface = pose.material.clone();
                    figure.custom_mesh = pose.model.is_loaded();
                    figure.model = pose.model.clone();
                    if let Some(clip) = &pose.animation {
                        figure.clip = clip.source.clone();
                        figure.phase = clip.time;
                        figure.once_only = !clip.looping;
                        figure.next_clip = clip.target.clone();
                        figure.next_phase = clip.target_time;
                        figure.next_loop = clip.target_loop;
                        figure.blend = clip.blend;
                    }
                }
                // Persistent status geometry follows the same visibility and
                // terrain projection as its owner. Leave room for cast bursts.
                if let Ok(rows) = &mut crests
                    && rows.len() < 24
                    && let Some(state) = effects
                {
                    let style = if state.root > 0 {
                        Some((6, 0.84, 0.61, -1.4))
                    } else if figure.warded {
                        Some((7, 1.16, 0.46, 1.9))
                    } else if figure.chilled {
                        Some((4, 0.32, 0.55, 0.3))
                    } else {
                        None
                    };
                    if let Some((kind, height, alpha, rate)) = style {
                        match spell_geometry(kind) {
                            Ok(model) => rows.push(ironwood_ui::Surge {
                                model,
                                x: figure.x,
                                z: figure.z,
                                y: figure.altitude + 0.03,
                                radius: figure.radius.max(0.35) * 1.62,
                                height: figure.height * height,
                                spin: (f64::from(self.tick) * rate + figure.x * 7.)
                                    .rem_euclid(360.),
                                alpha,
                            }),
                            Err(error) => crests = Err(error),
                        }
                    }
                }
                Some(figure)
            })
            .collect();
        match crests {
            Ok(rows) => publish_rows(ui, true, Ironwood::get_surges, Ironwood::set_surges, rows),
            Err(error) => {
                ui.set_surges(Vec::new());
                ui.set_hint(error.to_string());
            }
        }

        if !interpolating {
            publish_rows(
                ui,
                true,
                Ironwood::get_flight,
                Ironwood::set_flight,
                figures
                    .iter()
                    .filter(|f| f.kind == Kind::Kite as i64)
                    .cloned()
                    .collect(),
            );
        }
        publish_rows(
            ui,
            true,
            Ironwood::get_forts,
            Ironwood::set_forts,
            figures
                .iter()
                .filter(|f| f.kind == Kind::Keep as i64 || f.kind == Kind::Citadel as i64)
                .cloned()
                .collect(),
        );
        let mut sparks = Vec::new();
        for hit in self
            .numbers
            .iter()
            .filter(|n| n.amount < 0 && n.age < 9 && self.blue.vision.sees(n.pos))
            .take(16)
        {
            let t = f64::from(hit.age) / 9.;
            for i in 0..7 {
                let angle = hit.pos.1 + f64::from(i) * 2.4;
                let radius = 0.06 + t * (0.34 + 0.14 * f64::from(i % 3));
                sparks.push(Effect {
                    x: hit.pos.0 + angle.cos() * radius,
                    z: hit.pos.1 + angle.sin() * radius,
                    altitude: self.surface.height(hit.pos) + 0.63 + t * (1.35 + angle.cos() * 0.55)
                        - 1.65 * t * t,
                    radius: if i % 2 == 0 { 3.2 } else { 2.2 },
                    phase: t,
                    kind: i64::from(i % 2),
                });
            }
        }
        visual_rows!(
            sparks,
            model_sparks,
            bind_model_sparks,
            get_sparks,
            set_sparks
        );
        publish_rows(
            ui,
            true,
            Ironwood::get_altars,
            Ironwood::set_altars,
            figures
                .iter()
                .filter(|f| f.kind == Kind::Altar as i64)
                .cloned()
                .collect(),
        );
        publish_rows(
            ui,
            true,
            Ironwood::get_hero_lights,
            Ironwood::set_hero_lights,
            figures
                .iter()
                .filter(|f| f.chosen && matches!(f.kind, 11 | 18 | 29))
                .take(3)
                .cloned()
                .collect(),
        );
        if let Some((published, ids)) = published.zip(ids) {
            if !published.props.is_empty() || !ui.get_actor_props().is_empty() {
                publish_rows(
                    ui,
                    true,
                    Ironwood::get_actor_props,
                    Ironwood::set_actor_props,
                    published.props.clone(),
                );
            }
            published.publish(ui, ids, figures, self.tick);
        } else {
            ui.set_figures(figures);
        }
    }
}

/// Start the same seeded battle in both the native and fixed-clock benchmarks.
pub fn issue_benchmark_orders(ui: &mut Ironwood) -> Result<(), String> {
    for slot in [7, 0, 3] {
        if slot == 3 {
            ui.invoke_action(if ui.get_modern() { "all-army" } else { "1" }.into());
        }
        let key = ui
            .get_commands()
            .into_iter()
            .find(|c| c.slot == slot)
            .ok_or_else(|| format!("missing slot {slot}"))?
            .key;
        eprintln!("ironwood slot={slot} key={key}");
        ui.invoke_action(key);
    }
    let scale = ui.get_map_scale();
    ui.invoke_send("map-order".into(), 0., 0., 61. / scale, -10. / scale);
    Ok(())
}

/// The owner must outlive the event loop. Dropping it releases both signal slots.
pub fn launch(uhd: bool) -> (Ironwood, SceneScope) {
    launch_player(uhd, Battle::new(), None, None)
}

pub fn host(uhd: bool, port: u16) -> std::io::Result<(Ironwood, SceneScope)> {
    play(uhd, Some(port), None, None)
}

pub fn play(
    uhd: bool,
    port: Option<u16>,
    seed: Option<u64>,
    record: Option<&std::path::Path>,
) -> std::io::Result<(Ironwood, SceneScope)> {
    configured(uhd, port, seed, record, Arena::Ford, Bot::Normal)
}

pub fn lobby(uhd: bool) -> (Ironwood, SceneScope) {
    let mut game = Battle::new();
    game.setup = true;
    launch_player(uhd, game, None, None)
}

pub fn configured(
    uhd: bool,
    port: Option<u16>,
    seed: Option<u64>,
    record: Option<&std::path::Path>,
    arena: Arena,
    bot: Bot,
) -> std::io::Result<(Ironwood, SceneScope)> {
    begin(Launch {
        uhd,
        port,
        seed,
        record,
        arena,
        bot,
        map: None,
        houses: Default::default(),
    })
}

pub fn custom(
    uhd: bool,
    port: Option<u16>,
    seed: Option<u64>,
    record: Option<&std::path::Path>,
    path: &std::path::Path,
    bot: Bot,
) -> std::io::Result<(Ironwood, SceneScope)> {
    begin(Launch {
        uhd,
        port,
        seed,
        record,
        arena: Arena::Custom,
        bot,
        map: Some(path),
        houses: Default::default(),
    })
}

pub struct Launch<'a> {
    pub uhd: bool,
    pub port: Option<u16>,
    pub seed: Option<u64>,
    pub record: Option<&'a std::path::Path>,
    pub arena: Arena,
    pub bot: Bot,
    pub map: Option<&'a std::path::Path>,
    pub houses: [House; 2],
}

/// Play an isolated Studio draft without opening or retaining a map file.
pub fn playtest(map: xrack_game::map::WorldMap) -> std::io::Result<(Ironwood, SceneScope)> {
    playtest_with_assets(map, Default::default(), false)
}
pub fn playtest_with_assets(
    map: xrack_game::map::WorldMap,
    assets: Rc<xrack_game_editor::assets::Assets>,
    uhd: bool,
) -> std::io::Result<(Ironwood, SceneScope)> {
    start_project_match(map, assets, uhd, None, None)
}
fn start_project_match(
    map: xrack_game::map::WorldMap,
    assets: Rc<xrack_game_editor::assets::Assets>,
    uhd: bool,
    record: Option<&std::path::Path>,
    snapshot: Option<std::fs::File>,
) -> std::io::Result<(Ironwood, SceneScope)> {
    let scenario = maps::Scenario::new(map)?;
    let mut game = Battle::from_layout(1, Arena::Custom, Bot::Normal, Some(scenario));
    game.set_houses(Default::default());
    let runner = authored::Runner::new(&mut game, assets)?;
    let tape = record
        .map(|path| {
            project_tape::Tape::create(path, game.wilds.seed, game.scenario.as_deref(), snapshot)
        })
        .transpose()?;
    let (ui, scope, _) = bind_player(uhd, game, None, tape, runner);
    Ok((ui, scope))
}
pub fn play_project(
    root: &std::path::Path,
    level: Option<&str>,
    uhd: bool,
) -> std::io::Result<(Ironwood, SceneScope)> {
    play_project_recording(root, level, uhd, None)
}
pub fn play_project_recording(
    root: &std::path::Path,
    level: Option<&str>,
    uhd: bool,
    record: Option<&std::path::Path>,
) -> std::io::Result<(Ironwood, SceneScope)> {
    let doc = xrack_game_editor::ProjectDocument::game_level(root, level, "ironwood")?;
    let (assets, snapshot) = authored::project_assets(&doc, record.is_some())?;
    start_project_match(
        xrack_game::map::WorldMap::from_tiled(&doc.bytes)?,
        assets,
        uhd,
        record,
        snapshot,
    )
}

pub const BRUSHES: [&str; 11] = [
    "Raise", "Lower", "Smooth", "Flatten", "Water", "Bridge", "Road", "Grass", "Earth", "Rock",
    "Restore",
];
/// Both embedded and isolated Studio viewports commit one mirrored stroke.
fn paint_terrain(
    map: &xrack_game::map::WorldMap,
    from: Pos,
    to: Pos,
    brush: usize,
    radius: u8,
) -> std::io::Result<xrack_game::map::WorldMap> {
    use xrack_game::terrain::{Brush, Surface};
    if !(1..=16).contains(&radius) {
        return Err(std::io::Error::other("Invalid terrain radius"));
    }
    let mut next = map.clone();
    let base = terrain::initial()?;
    let t = next.scene.terrain.get_or_insert_with(|| base.clone());
    let start = [from.0, from.1];
    let tool = match brush {
        0 => Brush::Raise(30),
        1 => Brush::Raise(-30),
        2 => Brush::Smooth,
        3 => Brush::Flatten((t.elevation(start) * 100.).round() as i16),
        4 => Brush::Paint(Surface::Water),
        5 => Brush::Paint(Surface::Bridge),
        6 => Brush::Paint(Surface::Road),
        7 => Brush::Paint(Surface::Grass),
        8 => Brush::Paint(Surface::Earth),
        9 => Brush::Paint(Surface::Rock),
        10 => Brush::Restore(&base),
        _ => return Err(std::io::Error::other("Unknown terrain brush")),
    };
    t.stroke(start, [to.0, to.1], f64::from(radius) * 0.5, tool, true)?;
    if *t == base {
        next.scene.terrain = None;
    }
    maps::validate(&next)?;
    Ok(next)
}
/// Only the local playtest host receives access to the simulation.
pub struct Playtest {
    origins: std::collections::BTreeMap<xrack_ecs::Entity, (u32, skirmish::Side)>,
    game: Rc<RefCell<Battle>>,
    published: Rc<RefCell<Option<PublishedFigures>>>,
}
impl Playtest {
    pub fn registry() -> Result<xrack_ecs::Registry, xrack_ecs::EditError> {
        let mut registry = xrack_ecs::Registry::default();
        balance::register(&mut registry)?;
        battle::register_debug(&mut registry)?;
        Ok(registry)
    }
    pub fn label(w: &xrack_ecs::World, id: xrack_ecs::Entity) -> Option<String> {
        let unit = w.get::<battle::Unit>(id)?;
        (!matches!(unit.kind, Kind::Wood | Kind::Mine)).then(|| unit.kind.name().to_owned())
    }
    pub fn actor_health(&self) -> std::collections::BTreeMap<u32, i64> {
        bindings::health(&self.game.borrow(), &self.origins)
    }
    pub fn apply_poses(&self, poses: &bindings::Poses) {
        let mut state = self.published.borrow_mut();
        let rows = state.get_or_insert_with(PublishedFigures::default);
        bindings::apply(&mut self.game.borrow_mut(), &self.origins, rows, poses);
    }
    pub fn selection(&self) -> Option<xrack_ecs::Entity> {
        let game = self.game.borrow();
        let focus = game.focused();
        game.inspected_unit().map(|(id, _)| id).or_else(|| {
            game.picked
                .iter()
                .copied()
                .find(|&id| game.unit(id).is_some_and(|u| Some(u.kind) == focus))
                .or_else(|| game.picked.first().copied())
        })
    }
    pub fn camera(&self) -> [f64; 3] {
        let g = self.game.borrow();
        [g.pan.0, g.pan.1, g.zoom]
    }
    pub fn restore_camera(&self, ui: &mut Ironwood, [x, z, zoom]: [f64; 3]) {
        let mut g = self.game.borrow_mut();
        g.pan = Pos(x, z);
        g.zoom = zoom;
        g.draw_view(ui);
    }
    pub fn center(&self, ui: &mut Ironwood, point: &xrack_game::map::Placement) {
        let mut g = self.game.borrow_mut();
        g.center(maps::position(point));
        g.draw_view(ui);
    }
    pub fn project(&self, map: &xrack_game::map::WorldMap) -> Vec<[u32; 3]> {
        let g = self.game.borrow();
        let mut out = Vec::new();
        for p in &map.objects {
            let at = maps::position(p);
            for side in skirmish::Side::ALL {
                let Pos(x, y) = g.screen(side.position(at));
                if (0.0..1280.).contains(&x) && (49.0..544.).contains(&y) {
                    out.push([p.id, x as u32, y as u32]);
                }
            }
        }
        out
    }
    fn ground(&self, [x, y]: [u16; 2]) -> Pos {
        self.game.borrow().ground(Pos(x.into(), y.into()))
    }
    pub fn map_point(&self, at: [u16; 2]) -> [u32; 2] {
        maps::pixel(maps::west(self.ground(at)))
    }
    pub fn hit(&self, map: &xrack_game::map::WorldMap, at: [u16; 2]) -> Option<u32> {
        let g = self.game.borrow();
        let cursor = Pos(at[0].into(), at[1].into());
        if let Some(body) = g.pick(cursor, &g.bodies()) {
            return self.origins.get(&body.id).map(|(id, _)| *id);
        }
        let pos = maps::west(g.ground(cursor));
        map.objects
            .iter()
            .map(|o| (o.id, maps::position(o).dist(pos)))
            .filter(|(_, d)| *d <= 1.2)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }
    pub fn drag(&self, from: [u16; 2], to: [u16; 2]) -> [i32; 2] {
        let a = self.ground(from);
        let b = self.ground(to);
        let scale = if a.0 > 0. { -100. } else { 100. };
        [
            ((b.0 - a.0) * scale).round() as i32,
            ((b.1 - a.1) * scale).round() as i32,
        ]
    }
    pub fn paint(
        &self,
        map: &xrack_game::map::WorldMap,
        from: [u16; 2],
        to: [u16; 2],
        brush: usize,
        radius: u8,
    ) -> std::io::Result<xrack_game::map::WorldMap> {
        paint_terrain(map, self.ground(from), self.ground(to), brush, radius)
    }
    pub fn tick(&self) -> u64 {
        self.game.borrow().tick.into()
    }
    pub fn world(&self) -> std::cell::Ref<'_, xrack_ecs::World> {
        std::cell::Ref::map(self.game.borrow(), |g| &g.world)
    }
    pub fn world_mut(&self) -> std::cell::RefMut<'_, xrack_ecs::World> {
        std::cell::RefMut::map(self.game.borrow_mut(), |g| &mut g.world)
    }
    /// A presentation request changes only the sampled display rows.
    pub fn sample_motion(&self, ui: &mut Ironwood, alpha: f64) {
        if (0.0..=1.0).contains(&alpha)
            && let Some(rows) = self.published.borrow_mut().as_mut()
            && rows.sample_phase != alpha
        {
            rows.sample(ui, alpha);
        }
    }
    pub fn redraw(&self, ui: &mut Ironwood) {
        self.game
            .borrow()
            .draw_updates(ui, self.published.borrow_mut().as_mut());
    }
}
pub fn inspectable_playtest(
    map: xrack_game::map::WorldMap,
) -> std::io::Result<(Ironwood, SceneScope, Playtest)> {
    let scenario = maps::Scenario::new(map.clone())?;
    let mut game = Battle::from_layout(1, Arena::Custom, Bot::Normal, Some(scenario));
    game.set_houses(Default::default());
    let origins = authoring_origins(&game, &map);
    let (ui, scope, mut access) = bind_player(false, game, None, None, None);
    access.origins = origins;
    Ok((ui, scope, access))
}

pub fn begin(launch: Launch<'_>) -> std::io::Result<(Ironwood, SceneScope)> {
    let Launch {
        uhd,
        port,
        seed,
        record,
        arena,
        bot,
        map,
        houses,
    } = launch;
    let (scenario, arena) = if let Some(path) = map {
        let mut file = xrack_game::map::MapFile::new(path);
        let scenario = maps::Scenario::new(file.load(|_| Ok(()))?)?;
        (Some(scenario), Arena::Custom)
    } else {
        (None, arena)
    };
    let mut game = seed.map_or_else(Battle::new, Battle::seeded);
    game.scenario = scenario;
    let seed = game.wilds.seed;
    let mut file = record
        .map(|path| project_tape::Tape::create(path, seed, game.scenario.as_deref(), None))
        .transpose()?;
    let feed = port
        .map(|port| link::serve(port, seed, game.scenario.as_deref()))
        .transpose()?;
    for (code, at) in [
        ("match", Pos(arena as u8 as f64, bot as u8 as f64)),
        (
            "houses",
            Pos(houses[0] as u8 as f64, houses[1] as u8 as f64),
        ),
    ] {
        let settings = Event::input(code, at, Pos::default())
            .ok_or_else(|| std::io::Error::other("invalid lobby order"))?;
        if let Some(f) = &mut file {
            settings.write(f)?;
        }
        if let Some(tx) = &feed {
            tx.send(settings)
                .map_err(|_| std::io::Error::other("spectator disconnected"))?;
        }
        settings.apply(&mut game);
    }
    let runner = authored::Runner::new(&mut game, Default::default())?;
    let (ui, scope, _) = bind_player(uhd, game, feed, file, runner);
    Ok((ui, scope))
}

pub fn resume(uhd: bool, path: &std::path::Path) -> std::io::Result<(Ironwood, SceneScope)> {
    let (game, runner) = authored::restore(path)?;
    let (ui, scope, _) = bind_player(uhd, game, None, None, runner);
    Ok((ui, scope))
}

pub fn replay(uhd: bool, path: &std::path::Path) -> std::io::Result<(Ironwood, SceneScope)> {
    let (mut game, tape) = project_tape::Tape::open(path)?;
    let runner = authored::Runner::new(&mut game, tape.assets.clone())?;
    let mut rows = PublishedFigures::default();
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(uhd);
    ui.set_spectator(true);
    let mut landscape = Landscape::default();
    landscape.update(&game, &mut ui);
    if let Some(r) = &runner {
        r.present(&game, &mut rows);
        game.draw_updates(&mut ui, Some(&mut rows));
    } else {
        game.draw(&mut ui);
    }
    let state = RefCell::new((game, tape, landscape, runner, rows));
    scope.keep(ui.frame().connect_component(ui.as_weak(), move |ui, ()| {
        let mut state = state.borrow_mut();
        let (game, tape, landscape, runner, rows) = &mut *state;
        let mut end = None;
        // Never advance more than one simulation step per playback frame.
        for _ in 0..128 {
            match tape.next_event() {
                Ok(Some(event)) => {
                    if let Err(e) = authored::event(game, runner, event) {
                        end = Some(e.to_string());
                        break;
                    }
                    if event == Event::Step {
                        break;
                    }
                }
                Ok(None) => {
                    end = Some("Replay complete".to_owned());
                    break;
                }
                Err(e) => {
                    end = Some(format!("Replay interrupted · {e}"));
                    break;
                }
            }
        }
        if let Some(r) = runner {
            r.present(game, rows);
            game.draw_updates(ui, Some(rows));
        } else {
            game.draw(ui);
        }
        landscape.update(game, ui);
        if let Some(message) = end {
            ui.set_playing(false);
            ui.set_hint(message);
        }
    }));
    ui.set_playing(true);
    Ok((ui, scope))
}

fn launch_player(
    uhd: bool,
    game: Battle,
    feed: Option<std::sync::mpsc::SyncSender<Event>>,
    record: Option<std::fs::File>,
) -> (Ironwood, SceneScope) {
    let (ui, scope, _) = bind_player(uhd, game, feed, record, None);
    (ui, scope)
}

fn bind_player(
    uhd: bool,
    game: Battle,
    feed: Option<std::sync::mpsc::SyncSender<Event>>,
    mut record: Option<std::fs::File>,
    mut runner: Option<authored::Runner>,
) -> (Ironwood, SceneScope, Playtest) {
    let published = Rc::new(RefCell::new(
        (std::env::var("XRACK_IRONWOOD_INCREMENTAL").as_deref() != Ok("0"))
            .then(PublishedFigures::default),
    ));
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(uhd);
    if std::env::var("XRACK_IRONWOOD_PREFETCH").as_deref() != Ok("0") {
        let zoom = game.zoom;
        let sizes = [2.4, 3.6, 4.8]
            .into_iter()
            .flat_map(|extent| {
                (0..14).map(move |age| {
                    let radius = pulse_radius(f64::from(age) / 14., extent) * zoom;
                    [(radius * 90.) as f32, (radius * orders::DEPTH * 2.) as f32]
                })
            })
            .collect();
        xrack_assets::register_svg_sequence(&mut scope, ui.get_pulse_art(), sizes);
    }
    // Offscreen composition may round color channels differently. Keep it
    // opt-in while comparing the retained HUD to direct painting.
    ui.set_retain_hud(std::env::var_os("XRACK_IRONWOOD_RETAIN_HUD").is_some_and(|v| v == "1"));
    // Resolve loose PCM files both in a signed .app and in Bazel runfiles.
    let app_assets = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("../Resources/assets")));
    let runfiles = std::env::current_dir()
        .ok()
        .map(|dir| dir.join("examples/ironwood/assets"));
    if let Some(path) = [app_assets, runfiles]
        .into_iter()
        .flatten()
        .find(|dir| dir.join("horn.wav").is_file())
    {
        ui.set_sounds(format!("{}/", path.display()));
    }

    let mut landscape = Landscape::default();
    landscape.update(&game, &mut ui);
    if let Some(r) = &runner {
        r.present(
            &game,
            published
                .borrow_mut()
                .get_or_insert_with(PublishedFigures::default),
        );
    }
    game.draw_updates(&mut ui, published.borrow_mut().as_mut());
    ui.set_profiling_allowed(record.is_none() && feed.is_none());
    let mut feed = feed;
    let mut last_hero = None;
    let shared = Rc::new(RefCell::new(game));
    let access = Playtest {
        origins: Default::default(),
        game: shared.clone(),
        published: published.clone(),
    };
    let mut player = player_thread::Player::new(shared);
    let mut pending_phase = 0.;
    enum Turn<'a> {
        Step,
        Input(&'a str, Pos, Pos),
        Sample(f64),
    }
    let apply = Rc::new(RefCell::new(move |ui: &mut Ironwood, turn: Turn<'_>| {
        let phase = match turn {
            Turn::Sample(alpha) => Some(alpha),
            _ => None,
        };
        if let Some(alpha) = phase {
            pending_phase = alpha;
        }
        match player.collect(phase.is_none()) {
            Ok(true) => {
                let Some(owner) = player.ready() else { return };
                let game = owner.borrow();
                {
                    let mut cache = published.borrow_mut();
                    if let Some(p) = cache.as_mut() {
                        p.ready_phase = Some(if matches!(turn, Turn::Step) {
                            1.
                        } else {
                            pending_phase
                        });
                    }
                    if ui.get_system_open() {
                        game.publish_profile(ui);
                    }
                    game.draw_updates(ui, cache.as_mut());
                    if let Some(p) = cache.as_mut() {
                        p.ready_phase = None;
                    }
                    landscape.update(&game, ui);
                }
                ui.set_step_pending(false);
                ui.invoke_play_cue();
                // A catch-up delivery may have been scheduled before the
                // completed step ended the match. Never record a phantom step.
                if matches!(turn, Turn::Step)
                    && (game.paused || game.setup || !game.result.is_empty())
                {
                    ui.set_cue(0);
                    return;
                }
            }
            Err(error) => {
                ui.set_step_pending(false);
                ui.set_playing(false);
                ui.set_hint(format!("Simulation stopped: {error}"));
                return;
            }
            Ok(false) => {}
        }
        let input = match turn {
            Turn::Step => None,
            Turn::Input(code, a, p) => Some((code, a, p)),
            Turn::Sample(alpha) => {
                // Hold the last target while the new interval is pending.
                let alpha = if player.ready().is_some() { alpha } else { 1. };
                if let Some(p) = published.borrow_mut().as_mut()
                    && p.sample_phase != alpha
                {
                    p.sample(ui, alpha);
                }
                return;
            }
        };
        let Some(owner) = player.ready() else { return };
        let mut guard = owner.borrow_mut();
        let game = &mut *guard;
        // Only a consecutive repeat of the same hero key with no
        // intervening tick, or command is a pure recenter.
        let prior = last_hero.take();
        let event = match input {
            None => Event::Step,
            Some((code, a, p)) => {
                if code == "ecs-panel"
                    || (ui.get_system_open() && code.eq_ignore_ascii_case("escape"))
                {
                    if !ui.get_profiling_allowed() {
                        return;
                    }
                    let open = !ui.get_system_open();
                    ui.set_system_open(open);
                    game.simulation.set_profiling(open);
                    if open {
                        game.publish_profile(ui);
                    }
                    return;
                }
                if ui.get_system_open() && code == "configure" {
                    ui.set_system_open(false);
                    game.simulation.set_profiling(false);
                }
                let Some(event) = Event::input(code, a, p) else {
                    return;
                };
                event
            }
        };
        if let Some(file) = &mut record
            && let Err(e) = event.write(file)
        {
            record = None;
            eprintln!("Recording stopped: {e}");
            game.hint = "Could not write replay, Recording stopped".into();
        }
        if feed.as_ref().is_some_and(|tx| tx.try_send(event).is_err()) {
            // Never omit an event and continue an already divergent replay.
            feed = None;
            eprintln!("Spectator disconnected. Continuing locally.");
        }
        let view_only = input.is_some_and(|(code, _, _)| {
            if game.setup || ui.get_system_open() {
                return false;
            }
            last_hero = ["f1", "f2", "f3"]
                .iter()
                .position(|v| code.eq_ignore_ascii_case(v));
            (last_hero.is_some() && last_hero == prior)
                || [
                    "pan",
                    "map",
                    "wheel",
                    "z",
                    "arrowleft",
                    "arrowright",
                    "arrowup",
                    "arrowdown",
                ]
                .iter()
                .any(|v| code.eq_ignore_ascii_case(v))
        });
        let can_dispatch = event == Event::Step
            && runner.is_none()
            && !game.paused
            && !game.setup
            && game.result.is_empty()
            && ui.get_threaded_simulation()
            && ui.get_smooth_motion()
            && published.borrow().is_some();
        drop(guard);
        if can_dispatch && player.start() {
            pending_phase = xrack_runtime::current_step_interpolation().unwrap_or(0.);
            xrack_runtime::coalesce_frame_presentation();
            ui.set_step_pending(true);
            return;
        }
        let Some(owner) = player.ready() else { return };
        let mut guard = owner.borrow_mut();
        let game = &mut *guard;
        if let Err(error) = authored::event(game, &mut runner, event) {
            game.paused = true;
            ui.set_playing(false);
            ui.set_hint(error.to_string());
            return;
        }
        if let Some(r) = &runner {
            r.present(
                game,
                published
                    .borrow_mut()
                    .get_or_insert_with(PublishedFigures::default),
            );
        }
        if ui.get_system_open() {
            game.simulation.set_profiling(true);
            game.publish_profile(ui);
        }
        if view_only {
            game.draw_view(ui);
        } else {
            game.draw_updates(ui, published.borrow_mut().as_mut());
        }
        landscape.update(game, ui);
    }));
    let sampling = apply.clone();
    scope.keep(
        ui.sample_motion()
            .connect_component(ui.as_weak(), move |ui, seconds| {
                sampling.borrow_mut()(ui, Turn::Sample(display_fraction(*seconds)));
            }),
    );
    let input = apply.clone();
    scope.keep(
        ui.issue()
            .connect_component(ui.as_weak(), move |ui, (code, x, y, tx, ty)| {
                input.borrow_mut()(ui, Turn::Input(code, Pos(*x, *y), Pos(*tx, *ty)));
            }),
    );
    scope.keep(ui.frame().connect_component(ui.as_weak(), move |ui, ()| {
        apply.borrow_mut()(ui, Turn::Step)
    }));
    ui.set_playing(true);
    (ui, scope, access)
}

/// Read-only observer. The local clock drains network input even while the host
/// has paused the match or is waiting on the results screen.
pub fn watch(uhd: bool, port: u16) -> std::io::Result<(Ironwood, SceneScope)> {
    let (mut game, rx) = link::watch(port)?;
    let runner = authored::Runner::new(&mut game, Default::default())?;
    let rows = PublishedFigures::default();
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(uhd);
    ui.set_spectator(true);
    let state = RefCell::new((game, Landscape::default(), runner, rows));
    scope.keep(ui.frame().connect_component(ui.as_weak(), move |ui, ()| {
        let mut state = state.borrow_mut();
        let (game, landscape, runner, rows) = &mut *state;
        let mut disconnected = false;
        for _ in 0..64 {
            match rx.try_recv() {
                Ok(event) => {
                    if let Err(error) = authored::event(game, runner, event) {
                        ui.set_playing(false);
                        ui.set_hint(error.to_string());
                        return;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if let Some(r) = runner {
            r.present(game, rows);
            game.draw_updates(ui, Some(rows));
        } else {
            game.draw(ui);
        }
        landscape.update(game, ui);
        if disconnected {
            ui.set_playing(false);
            ui.set_hint("Spectator disconnected".into());
        }
    }));
    ui.set_playing(true);
    Ok((ui, scope))
}

/// Both seats use the normal input adapter and simulated visibility. Network
/// I/O runs off-thread. The UI only polls complete, ordered input frames.
pub fn duel_play(
    uhd: bool,
    addr: std::net::SocketAddr,
    join: bool,
    seed: Option<u64>,
    arena: Arena,
    map: Option<&std::path::Path>,
    house: House,
) -> std::io::Result<(Ironwood, SceneScope)> {
    let (game, socket) = if join {
        duel::Socket::join(addr, house)?
    } else {
        let scenario = map
            .map(|p| maps::Scenario::new(xrack_game::map::MapFile::new(p).load(|_| Ok(()))?))
            .transpose()?;
        duel::Socket::host(
            addr,
            seed.unwrap_or_else(|| Battle::new().wilds.seed),
            if scenario.is_some() {
                Arena::Custom
            } else {
                arena
            },
            scenario,
            house,
        )?
    };
    mount_duel(uhd, game, socket, Default::default())
}

fn mount_duel(
    uhd: bool,
    mut game: duel::Duel,
    socket: duel::Socket,
    assets: Rc<xrack_game_editor::assets::Assets>,
) -> std::io::Result<(Ironwood, SceneScope)> {
    let runner = authored::Runner::new(&mut game.game, assets)?;
    if runner.is_none() {
        let link = player_thread::Link::Duel(Box::new((game, socket.worker()?)));
        return player_thread::network(uhd, link);
    }
    let mut rows = PublishedFigures::default();
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(uhd);
    let mut landscape = Landscape::default();
    game.view(|b| {
        landscape.update(b, &mut ui);
        if let Some(r) = &runner {
            r.present(b, &mut rows);
            b.draw_updates(&mut ui, Some(&mut rows));
        } else {
            b.draw(&mut ui);
        }
    });
    let worker = Rc::new(RefCell::new(socket.worker()?));
    let input = worker.clone();
    scope.keep(
        ui.issue()
            .connect_component(ui.as_weak(), move |ui, (code, x, y, tx, ty)| {
                if let Some(ev) = Event::input(code, Pos(*x, *y), Pos(*tx, *ty))
                    && !input.borrow_mut().enqueue(ev)
                {
                    ui.set_hint("Order unsupported online or input buffer full".into());
                }
            }),
    );
    let state = RefCell::new((game, landscape, runner, rows));
    scope.keep(ui.frame().connect_component(ui.as_weak(), move |ui, ()| {
        let mut state = state.borrow_mut();
        let (game, landscape, runner, rows) = &mut *state;
        match worker
            .borrow_mut()
            .advance(game, authored::turn_hook(runner))
        {
            Ok(true) => game.view(|b| {
                landscape.update(b, ui);
                if let Some(r) = runner {
                    r.present(b, rows);
                    b.draw_updates(ui, Some(rows));
                } else {
                    b.draw(ui);
                }
            }),
            Ok(false) => {}
            Err(e) => {
                ui.set_playing(false);
                ui.set_hint(format!("Multiplayer stopped · {e}"));
            }
        }
    }));
    ui.set_playing(true);
    Ok((ui, scope))
}

pub use battle::BattleSample;
pub use room::{Rules as RoomRules, Station};

/// Four verified clients, two armies and one native player window.
/// Wall time starts at the first game callback, after initial loading.
pub fn battle_benchmark(
    per_side: u16,
    seconds: u32,
    smooth: bool,
) -> std::io::Result<(Ironwood, SceneScope)> {
    battle_driver(
        room::endurance::Match::start(per_side)?,
        Some(seconds),
        smooth,
        None,
    )
}

/// Headless playback fixes the four command streams to simulation ticks.
pub fn battle_replay(per_side: u16) -> std::io::Result<(Ironwood, SceneScope)> {
    battle_driver(room::endurance::Replay::start(per_side)?, None, true, None)
}

/// Publish one diagnostic sample per verified fixed step, without changing
/// the commands, the rendering endpoint or the simulation clock.
pub fn measured_battle_replay(
    per_side: u16,
    trace: Rc<std::cell::Cell<BattleSample>>,
) -> std::io::Result<(Ironwood, SceneScope)> {
    battle_driver(
        room::endurance::Replay::start(per_side)?,
        None,
        true,
        Some(trace),
    )
}

fn battle_driver(
    session: impl room::endurance::Source + Send + 'static,
    seconds: Option<u32>,
    smooth: bool,
    trace: Option<Rc<std::cell::Cell<BattleSample>>>,
) -> std::io::Result<(Ironwood, SceneScope)> {
    use std::time::{Duration, Instant};
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(true);
    ui.set_smooth_motion(smooth);
    ui.set_benchmark_ticks(i64::MAX);
    ui.set_profiling_allowed(false);
    let projection = Rc::new(RefCell::new(PublishedFigures::default()));
    let mut landscape = Landscape::default();
    let publish =
        |ui: &mut Ironwood, b: &Battle, landscape: &mut Landscape, poses: &mut PublishedFigures| {
            landscape.update(b, ui);
            b.draw_updates(ui, Some(poses));
        };
    publish(
        &mut ui,
        session.battle(),
        &mut landscape,
        &mut projection.borrow_mut(),
    );
    let network = seconds.is_some();
    ui.set_threaded_simulation(cfg!(not(target_family = "wasm")));
    let mut clock = player_thread::Clock::new(session, trace.is_some());
    let mut start = None;
    let mut report = 0;
    let mut last = Duration::ZERO;
    let mut stopped = false;
    let update = Rc::new(RefCell::new(
        move |ui: &mut Ironwood, phase: Option<f64>| {
            if stopped {
                return;
            }
            let elapsed = start.get_or_insert_with(Instant::now).elapsed();
            let mut end = phase.is_none()
                && seconds.is_some_and(|s| elapsed >= Duration::from_secs(s.into()));
            let threaded = cfg!(not(target_family = "wasm")) && ui.get_threaded_simulation();
            let tick = phase.is_none();
            let result = (|| -> std::io::Result<()> {
                // Interactive network snapshots may be published between steps.
                // Deterministic playback publishes only on exact tick boundaries.
                if (tick && (clock.pending() || !network || !threaded))
                    || (!tick && network && clock.pending())
                {
                    let (changed, sample) = clock.finish(tick)?;
                    if changed {
                        let at = trace.as_ref().map(|_| Instant::now());
                        let mut poses = projection.borrow_mut();
                        if network {
                            poses.ready_phase = Some(phase.unwrap_or(1.));
                        }
                        publish(ui, clock.session()?.battle(), &mut landscape, &mut poses);
                        poses.ready_phase = None;
                        if let (Some(trace), Some(mut row), Some(at)) = (&trace, sample, at) {
                            row.publish_ns = at.elapsed().as_nanos();
                            trace.set(row);
                        }
                        last = elapsed;
                    }
                }
                if let Some(alpha) = phase {
                    let mut state = projection.borrow_mut();
                    let alpha = if network && clock.pending() {
                        1.
                    } else {
                        alpha
                    };
                    if state.sample_phase != alpha {
                        state.sample(ui, alpha);
                    }
                    return Ok(());
                }
                if elapsed.saturating_sub(last) > Duration::from_secs(10) {
                    return Err(std::io::Error::other("no verified steps"));
                }
                if network && (elapsed.as_secs() >= report || end) {
                    clock.session()?.report(elapsed, ui.get_figures().len());
                    report = elapsed.as_secs() + 1;
                }
                if threaded && !end {
                    clock.submit()?;
                }
                Ok(())
            })();
            if let Err(e) = result {
                eprintln!("match_error,{e}");
                ui.set_hint(e.to_string());
                end = true;
            }
            if end {
                stopped = true;
                ui.set_benchmark_ticks(1);
            }
        },
    ));
    let sampling = update.clone();
    scope.keep(
        ui.sample_motion()
            .connect_component(ui.as_weak(), move |ui, seconds| {
                sampling.borrow_mut()(ui, Some(display_fraction(*seconds)));
            }),
    );
    scope.keep(ui.frame().connect_component(ui.as_weak(), move |ui, ()| {
        update.borrow_mut()(ui, None);
    }));
    ui.set_playing(true);
    Ok((ui, scope))
}

/// Play with a second commander per army or follow any connected commander.
pub fn room_play(
    uhd: bool,
    addr: std::net::SocketAddr,
    seat: Station,
    rules: Option<RoomRules>,
) -> std::io::Result<(Ironwood, SceneScope)> {
    let session = room::Room::open(addr, seat, rules)?;
    player_thread::network(uhd, player_thread::Link::Room(Box::new(session), seat))
}
