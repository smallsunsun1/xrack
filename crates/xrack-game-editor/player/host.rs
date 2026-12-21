//! Shared touch player. The platform owns the event loop and keeps the
//! returned lifecycle callback alive until the window closes.
use player_ui::{FxBurst, FxLayer, Piece, PointLamp, StudioPlayer, TerrainBatch};
use std::{
    cell::RefCell,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};
use xrack_assets::cook::CookIndex;
use xrack_game::{
    combat::{Attributes, Vitals},
    effects::ParticleEffect,
};
use xrack_game::{
    foliage::{Species, mesh},
    presentation::SceneRows,
    scene::{SceneTransform, TRANSFORM},
};
pub use xrack_game_editor::GameProfile;
use xrack_game_editor::{
    dimensions,
    player::{PlayerProject, PlayerSession, PlayerStore},
};
use xrack_game_editor::{
    play::{Appearance, SceneLight},
    scenery,
};
use xrack_runtime::MeshAsset3D;
use xrack_runtime::{Color, Point3D, SceneScope, Vector3D};

fn append_effect(out: &mut Vec<FxLayer>, effect: &ParticleEffect, origin: [f64; 3]) {
    for layer in effect.layers.iter().filter(|l| l.enabled) {
        let l = layer.resolved();
        let [x, y, z] = std::array::from_fn(|i| origin[i] + f64::from(l.offset[i]) * 0.01);
        let spread = f64::from(l.spread) * 0.01;
        let lifetime = f64::from(l.lifetime) * 0.001;
        let bursts = if l.burst > 0 {
            vec![FxBurst {
                time: 0.,
                count: l.burst.into(),
            }]
        } else {
            vec![]
        };
        out.push(FxLayer {
            position: Point3D::new(x, y, z),
            color: Color(u32::from_be_bytes(l.rgba)),
            velocity: Vector3D::new(0., l.lift as f64 * 0.01, 0.),
            velocity_spread: Vector3D::new(spread, spread * 0.65, spread),
            gravity: Vector3D::new(0., l.gravity as f64 * 0.01, 0.),
            rate: l.rate.into(),
            bursts: bursts.into(),
            start_time: l.delay as f64 * 0.001,
            seed: l.seed.into(),
            size: l.size as f64 * 0.01,
            end_size: l.end_size as f64 * 0.01,
            lifetime,
            fade_out: lifetime * 0.45,
            intensity: l.intensity as f64 * 0.01,
            trail_segments: l.trail.into(),
            trail_duration: lifetime * 0.45,
            trail_end_scale: 0.,
            max_particles: l.capacity() as i64,
            layers: 1,
            enabled: true,
        });
    }
}

struct Play {
    project: PlayerProject,
    saves: PathBuf,
    index: usize,
    pending: Option<usize>,
    game: PlayerSession,
    pieces: SceneRows<Piece, u32>,
    scenery: SceneRows<Piece, u32>,
    attach_cells: bool,
    oak: MeshAsset3D,
    start: Instant,
    active: bool,
    paused: bool,
}
impl Play {
    // Prepare static geometry before replacing the active level. Mesh and
    // instance handles are retained for the lifetime of this presentation.
    fn stage(ui: &mut StudioPlayer, game: &PlayerSession) -> io::Result<()> {
        let map = &game.simulation.session.scene;
        let terrain = scenery::terrain_mesh(map)?;
        let [tx, tz] = scenery::ground_scale(map);
        let forest = scenery::foliage(map, game.assets())?
            .into_iter()
            .map(|(model, table)| TerrainBatch { model, table })
            .collect();
        let (width, depth, unit) = dimensions(map);
        ui.set_ground_width(width / unit);
        ui.set_ground_depth(depth / unit);
        ui.set_has_terrain(terrain.is_loaded());
        ui.set_terrain(terrain);
        ui.set_terrain_x(tx);
        ui.set_terrain_z(tz);
        ui.set_forest(forest);
        Ok(())
    }
    fn draw(&mut self, ui: &mut StudioPlayer) -> io::Result<()> {
        let focus = self.game.focus_position();
        if self.game.update_cells(focus)? || self.attach_cells {
            self.publish_cells()?;
            self.attach_cells = false;
        }
        let partitioned = self.game.cell_usage().total != 0;
        ui.set_center_x(if partitioned { focus[0] } else { 0. });
        ui.set_center_z(if partitioned { focus[2] } else { 0. });
        let sim = &self.game.simulation;
        let session = &sim.session;
        let world = &session.runtime.app.world;
        let time = session.runtime.app.time();
        let seconds = time.tick as f64 * time.delta.as_secs_f64();
        ui.set_level(self.project.catalog().names()[self.index].clone());
        ui.set_multiple(self.project.catalog().names().len() > 1);
        ui.set_has_skill(self.game.has_skill());
        let hero = session.hero();
        let stats = hero.and_then(|e| world.get::<Attributes>(e));
        let life = hero.and_then(|e| world.get::<Vitals>(e));
        ui.set_hp(life.map_or(0, |v| v.health.into()));
        ui.set_max_hp(stats.map_or(0, |v| v.health.into()));
        ui.set_mana(life.map_or(0, |v| v.mana.into()));
        ui.set_max_mana(stats.map_or(0, |v| v.mana.into()));
        let mut effects = Vec::new();
        let mut lamps = Vec::new();
        let mut ids = Vec::with_capacity(session.scene.objects.len());
        let mut pieces = Vec::with_capacity(ids.capacity());
        for p in &session.scene.objects {
            let Some(entity) = session.entity(p.id) else {
                continue;
            };
            let Some(matrix) = session.world_pose(p.id) else {
                continue;
            };
            let origin = matrix.origin();
            let [x, y, z] = [origin.x, origin.y, origin.z];
            if let Some(l) = world
                .get::<SceneLight>(entity)
                .filter(|v| v.enabled && v.energy > 0)
            {
                let [r, g, b] = l.rgb;
                lamps.push(PointLamp {
                    x,
                    y: y + f64::from(l.height_cm) * 0.01,
                    z,
                    rgb: Color(u32::from_be_bytes([r, g, b, 255])),
                    power: f64::from(l.energy) * 0.01,
                    radius: f64::from(l.radius_cm) * 0.01,
                });
            }
            if let Some(effect) = world.get::<ParticleEffect>(entity) {
                append_effect(&mut effects, effect, [x, y, z]);
            }
            let data = sim.poses().get(&p.id);
            let hero = p.kind == "spawn";
            let mut asset = data.map(|v| v.model.clone()).unwrap_or_default();
            let tree = !asset.is_loaded() && matches!(p.kind.as_str(), "oak" | "wood");
            if tree {
                asset = self.oak.clone();
            }
            let imported = asset.is_loaded();
            let out = session.actors.get(p.id).unwrap_or_default();
            let look = out.apply(world.get::<Appearance>(entity).copied().unwrap_or_default());
            let mut scale = [f64::from(look.scale) * 0.01; 3];
            let mut angles = [
                f64::from(look.pitch),
                f64::from(look.yaw),
                f64::from(look.roll),
            ];
            if session
                .scene
                .scene
                .components(p.id)
                .is_some_and(|c| c.contains_key(TRANSFORM))
            {
                let pose = SceneTransform::from_matrix(matrix)?;
                if out.pose.is_none() {
                    scale = [pose.scale_x, pose.scale_y, pose.scale_z];
                    angles[1] = pose.yaw;
                }
                if out.tilt.is_none() {
                    angles[0] = pose.pitch;
                    angles[2] = pose.roll;
                }
            }
            let [pitch, yaw, roll] = angles;
            let yaw = (yaw + seconds * f64::from(look.spin)) % 360.;
            let camp = !imported && p.kind == "camp";
            let size = if tree {
                [1.65; 3]
            } else if camp {
                [2.4, 1.4, 1.9]
            } else {
                [1.; 3]
            };
            let [sx, sy, sz] = std::array::from_fn(|i| size[i] * scale[i]);
            let tint = data.and_then(|v| v.tint).unwrap_or(Color(if imported {
                0xffffffff
            } else if hero {
                0xffd16dff
            } else if camp {
                0x9f5237ff
            } else {
                0x80c3d3ff
            }));
            let clip = data.and_then(|v| v.animation.clone()).unwrap_or_default();
            ids.push(p.id);
            pieces.push(Piece {
                x,
                y: if imported { y } else { y + 0.5 * sy },
                z,
                sx,
                sy,
                sz,
                pitch,
                yaw,
                roll,
                hero,
                tint,
                imported,
                asset,
                surface: data.map(|v| v.material.clone()).unwrap_or_default(),
                layers: data
                    .into_iter()
                    .flat_map(|pose| &pose.layers)
                    .map(|layer| player_ui::PlayerLayer {
                        clip: layer.clip.clone(),
                        time: layer.time,
                        looping: layer.looping,
                        weight: layer.weight,
                        mode: layer.mode.name().into(),
                        root_node: layer.root.clone(),
                    })
                    .collect::<Vec<_>>()
                    .into(),
                clip: clip.source,
                seconds: clip.time,
                looping: clip.looping,
                target: clip.target,
                target_time: clip.target_time,
                target_loop: clip.target_loop,
                blend: clip.blend,
            });
        }
        self.pieces.update(ids, pieces).map_err(io::Error::other)?;
        if !effects.is_empty() {
            ui.set_effect_time(seconds);
        }
        if effects != ui.get_effects() {
            ui.set_effects(effects);
        }
        if lamps != ui.get_lamps() {
            ui.set_lamps(lamps);
        }
        Ok(())
    }
    // The visual page set changes far less often than the simulation clock.
    fn publish_cells(&mut self) -> io::Result<()> {
        let mut ids = Vec::new();
        let mut pieces = Vec::new();
        for row in self.game.static_visuals() {
            let pose = row.pose;
            let mut asset = row.model.clone();
            let tree = !asset.is_loaded() && matches!(row.kind.as_str(), "oak" | "wood");
            if tree {
                asset = self.oak.clone();
            }
            let imported = asset.is_loaded();
            let camp = !imported && row.kind == "camp";
            let scale = if tree {
                [1.65; 3]
            } else if camp {
                [2.4, 1.4, 1.9]
            } else {
                [1.; 3]
            };
            let sy = pose.scale_y * scale[1];
            ids.push(row.id);
            pieces.push(Piece {
                x: pose.x,
                y: if imported { pose.y } else { pose.y + sy * 0.5 },
                z: pose.z,
                sx: pose.scale_x * scale[0],
                sy,
                sz: pose.scale_z * scale[2],
                pitch: pose.pitch,
                yaw: pose.yaw,
                roll: pose.roll,
                asset,
                imported,
                tint: row.tint.unwrap_or(Color(if imported {
                    0xffffffff
                } else if camp {
                    0x9f5237ff
                } else {
                    0x80c3d3ff
                })),
                ..Default::default()
            });
        }
        self.scenery.update(ids, pieces).map_err(io::Error::other)
    }
    fn preload(&self) {
        if self.project.catalog().names().len() > 1 {
            let next = self.project.catalog().next(self.index, 1);
            if let Err(e) = self.project.preload(next) {
                eprintln!("Could not preload level: {e}");
            }
        }
    }
    fn switch(&mut self, ui: &mut StudioPlayer, next: usize) -> io::Result<()> {
        if self.project.load_status(next) == xrack_game_editor::player::LoadStatus::Pending {
            self.pending = Some(next);
            ui.set_notice("Loading level…".into());
            return Ok(());
        }
        self.pending = None;
        self.game.save()?;
        let staged = self.project.start(next, &self.saves)?;
        Self::stage(ui, &staged)?;
        self.scenery = SceneRows::default();
        self.attach_cells = true;
        ui.bind_model_scenery(self.scenery.model());
        self.pieces = SceneRows::default();
        ui.bind_model_pieces(self.pieces.model());
        self.game = staged;
        self.index = next;
        ui.set_notice(String::new());
        self.draw(ui)?;
        self.preload();
        Ok(())
    }
    fn foreground(&mut self, active: bool, paused: bool) -> io::Result<()> {
        let before = self.active && !self.paused;
        self.active = active;
        self.paused = paused;
        match (before, active && !paused) {
            (true, false) => self.game.suspend(),
            (false, true) => {
                self.game.resume();
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn command(&mut self, ui: &mut StudioPlayer, verb: &str, x: f64, z: f64) -> io::Result<()> {
        if verb != "frame" {
            ui.set_notice(String::new());
        }
        match verb {
            "pause" | "resume" => self.foreground(self.active, verb == "pause")?,
            "frame" if self.active && !self.paused => {
                if let Some(next) = self.pending {
                    return self.switch(ui, next);
                }
                if self.game.frame(self.start.elapsed())? > 0 {
                    self.draw(ui)?;
                }
            }
            "move" => {
                let target = scenery::pick_ground(
                    &self.game.simulation.session.scene,
                    [x, z],
                    ui.get_side_view(),
                )?;
                self.game.move_to(target)?;
            }
            "cast" if self.active && !self.paused => self.game.simulation.session.cast()?,
            "save" => {
                self.game.save()?;
                ui.set_notice("Saved".into());
            }
            "next" if self.active && !self.paused => {
                let next = self.project.catalog().next(self.index, 1);
                self.switch(ui, next)?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Mount a verified full package on first launch. Future launches read the
/// installed release. The host authenticates all remote updates separately.
pub fn mount<'a, F: FnMut(&Path, u64) -> io::Result<&'a [u8]>>(
    data: &Path,
    host: GameProfile,
    index: &[u8],
    fetch: F,
) -> io::Result<(StudioPlayer, impl Fn(bool) + use<F>)> {
    let content = data.join("releases");
    let saves = data.join("saves");
    fs::create_dir_all(&content)?;
    fs::create_dir_all(&saves)?;
    let store = PlayerStore::new(&content, &saves, host)?.streaming();
    let project = store.bootstrap(&CookIndex::decode(index)?, u64::MAX, fetch)?;
    let index = project.last_level(&saves)?;
    let game = project.start(index, &saves)?;
    let mut ui = StudioPlayer::new();
    Play::stage(&mut ui, &game)?;
    let scenery = SceneRows::default();
    ui.bind_model_scenery(scenery.model());
    let pieces = SceneRows::default();
    ui.bind_model_pieces(pieces.model());
    let mut play = Play {
        pieces,
        scenery,
        attach_cells: true,
        oak: mesh::model(Species::Oak, false)?,
        project,
        saves,
        index,
        pending: None,
        game,
        start: Instant::now(),
        active: true,
        paused: false,
    };
    play.draw(&mut ui)?;
    play.preload();
    let play = Rc::new(RefCell::new(play));
    let state = play.clone();
    let mut scope = SceneScope::new();
    scope.keep(
        ui.command()
            .connect_component(ui.as_weak(), move |ui, (verb, x, z)| {
                if let Err(e) = state.borrow_mut().command(ui, verb, *x, *z) {
                    ui.set_notice(e.to_string());
                }
            }),
    );
    let weak = ui.as_weak();
    Ok((ui, move |active| {
        let _keep = &scope;
        // Surface teardown may precede a background notification.
        // Saving the simulation must not depend on an attached window.
        let paused = play.borrow().paused;
        let result = play.borrow_mut().foreground(active, paused);
        if let Some(mut ui) = weak.upgrade() {
            ui.set_active(active);
            if let Err(e) = result {
                ui.set_notice(e.to_string());
            }
        } else if let Err(e) = result {
            eprintln!("Could not suspend the player: {e}");
        }
    }))
}
