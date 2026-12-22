//! Shared touch player. The platform owns the event loop and keeps the
//! returned lifecycle callback alive until the window closes.
use player_ui::{ActorStamp, ArtLayer, AtlasSheet, PlayerView};
use xrack_game::campaign::{Destination, SceneStack};
use xrack_game_editor::board::{self, Board, Pose};
use xrack_game_editor::interface::{GameSurface, HudAction};
xrack_game_editor::board_projection!(AtlasSheet, ActorStamp, ArtLayer, PlayerView);
use player_ui::{FxBurst, FxLayer, Piece, PointLamp, StudioPlayer, TerrainBatch};
use std::{
    cell::RefCell,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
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
    grids: xrack_game_editor::motion::blend::Grids,
    rigs: xrack_game_editor::motion::compose::RigCache,
    project: PlayerProject,
    saves: PathBuf,
    index: usize,
    surface: GameSurface,
    game: PlayerSession,
    board: Board,
    stamps: SceneRows<ActorStamp, u32>,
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
    fn stage(ui: &mut StudioPlayer, game: &PlayerSession) -> io::Result<Board> {
        use xrack_game::activity::{MovementAxis, PadButton};
        let map = &game.simulation.session.scene;
        let mut board = Board::default();
        let flat = board::flat(map);
        let floor = if flat {
            board.stage(map, &game.assets().images)?
        } else {
            None
        };
        let terrain = if flat {
            Default::default()
        } else {
            scenery::terrain_mesh(map)?
        };
        let [tx, tz] = scenery::ground_scale(map);
        let forest = if flat {
            Vec::new()
        } else {
            scenery::foliage(map, game.assets())?
        }
        .into_iter()
        .map(|(model, table)| TerrainBatch { model, table })
        .collect();
        let layers = if flat {
            board
                .layers(map, &game.assets().images)?
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let (lower, upper) = project_layers(layers);
        let (width, depth, unit) = dimensions(map);
        let session = &game.simulation.session;
        let controls = session.local_controls();
        let input = controls.map(|v| v.0);
        let jump = controls.and_then(|v| v.1);
        ui.set_has_stick(input.is_some_and(|i| {
            i.bindings()
                .iter()
                .any(|b| b.direction != MovementAxis::None)
        }));
        ui.set_stick_zone(input.map_or(0.18, |i| f64::from(i.dead_zone()) * 0.01));
        let touch = input.and_then(|i| {
            i.bindings()
                .iter()
                .find(|b| b.name == jump.unwrap_or("interact"))
                .or_else(|| {
                    i.bindings()
                        .iter()
                        .find(|b| b.button == PadButton::South && b.direction == MovementAxis::None)
                })
        });
        ui.set_touch_action(touch.map(|b| b.name.clone()).unwrap_or_default());
        ui.set_jump_control(jump.is_some());
        ui.set_ground_width(width / unit);
        ui.set_ground_depth(depth / unit);
        ui.set_has_terrain(terrain.is_loaded());
        ui.set_terrain(terrain);
        ui.set_terrain_x(tx);
        ui.set_terrain_z(tz);
        ui.set_forest(forest);
        ui.set_flat_map(flat);
        ui.set_map_overview(false);
        if let Some(t) = map.scene.terrain.as_ref().filter(|_| flat) {
            let [cols, rows] = t.size();
            ui.set_tile_columns(cols as i64);
            ui.set_tile_rows(rows as i64);
        }
        ui.set_under_art(lower);
        ui.set_over_art(upper);
        ui.set_floor_sheet(project_sheet(floor.unwrap_or_default()));
        ui.bind_model_floor_cells(board.tiles());
        if flat
            && board::platform_fallback(map)
            && let Some(t) = &map.scene.terrain
        {
            let (sheet, cells) = board.platforms(t);
            ui.set_platform_sheet(sheet);
            ui.bind_model_platform_cells(cells);
        } else {
            ui.set_platform_sheet(Default::default());
            ui.set_platform_cells(vec![]);
        }
        ui.set_tile_colors(if flat && map.scene.tileset.is_none() {
            map.scene
                .terrain
                .as_ref()
                .map(|t| board.colors(t).0)
                .unwrap_or_default()
        } else {
            Default::default()
        });
        Ok(board)
    }
    fn draw(&mut self, ui: &mut StudioPlayer) -> io::Result<()> {
        self.show_hud(ui)?;
        let focus = self.game.focus_position();
        if self.game.update_local_cells()? || self.attach_cells {
            self.publish_cells()?;
            self.attach_cells = false;
        }
        let partitioned = self.game.cell_usage().total != 0;
        ui.set_center_x(if partitioned { focus[0] } else { 0. });
        ui.set_center_z(if partitioned { focus[2] } else { 0. });
        let sim = &self.game.simulation;
        let session = &sim.session;
        self.rigs.retain_live(session);
        let camera = session.follow_view([1., 1.]);
        ui.set_follow_actor(camera.is_some());
        if let Some(rig) = camera {
            let [x, y, z] = rig.eye();
            ui.set_follow_eye(xrack_runtime::Point3D::new(x, y, z));
            let [x, y, z] = rig.center();
            ui.set_follow_aim(xrack_runtime::Point3D::new(x, y, z));
            ui.set_follow_fov(rig.field_of_view());
        }
        let world = &session.runtime.app.world;
        let time = session.runtime.app.time();
        let seconds = session.display_time();
        ui.set_level(self.project.catalog().names()[self.index].clone());
        let (speaker, beat, prompt, yes, no) = session.current_dialogue().unwrap_or_default();
        ui.set_dialogue_id(speaker.into());
        ui.set_dialogue_beat(beat.into());
        ui.set_dialogue_text(prompt.into());
        ui.set_dialogue_yes(yes.into());
        ui.set_dialogue_no(no.into());
        ui.set_multiple(self.project.catalog().names().len() > 1);
        ui.set_has_skill(self.game.has_skill());
        let hero = session.hero();
        let stats = hero.and_then(|e| world.get::<Attributes>(e));
        let life = hero.and_then(|e| world.get::<Vitals>(e));
        ui.set_hp(life.map_or(0, |v| v.health.into()));
        ui.set_max_hp(stats.map_or(0, |v| v.health.into()));
        ui.set_mana(life.map_or(0, |v| v.mana.into()));
        ui.set_max_mana(stats.map_or(0, |v| v.mana.into()));
        if ui.get_flat_map() {
            let [x, z, zoom] = board::focus(session);
            ui.set_board_focus_x(x);
            ui.set_board_focus_z(z);
            ui.set_board_zoom(zoom);
            self.board.update(time.tick);
            let poses = session.scene.objects.iter().filter_map(|p| {
                let pos = session.display_pose(p.id)?.origin();
                let entity = session.entity(p.id)?;
                let tint = if Some(entity) == hero {
                    0xffd16dff
                } else if p.kind == "camp" {
                    0x9f5237ff
                } else {
                    0x80c3d3ff
                };
                Some(Pose {
                    id: p.id,
                    position: [pos.x, pos.z],
                    tint: Color(tint),
                    selected: false,
                })
            });
            let actors = self.board.actors(
                &session.scene,
                &self.game.assets().images,
                Some(session),
                poses,
            );
            let ids = actors.iter().map(|a| a.actor.id).collect();
            self.stamps
                .update(ids, actors.into_iter().map(project_stamp).collect())
                .map_err(io::Error::other)?;
            return Ok(());
        }
        let mut effects = Vec::new();
        let mut lamps = Vec::new();
        let mut ids = Vec::with_capacity(session.scene.objects.len());
        let mut pieces = Vec::with_capacity(ids.capacity());
        for p in &session.scene.objects {
            let Some(entity) = session.entity(p.id) else {
                continue;
            };
            let Some(matrix) = session.display_pose(p.id) else {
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
            let motion = xrack_game_editor::motion::compose::playback(
                &mut self.grids,
                session,
                p.id,
                &asset,
            );
            let clip = motion.as_ref().map(|m| m.clip()).unwrap_or_default();
            let (overrides, lift) = if let Some(performance) = &motion {
                self.rigs.solve(
                    session,
                    p.id,
                    &asset,
                    performance,
                    xrack_game_editor::motion::constraints::Space {
                        map: &session.scene,
                        origin: [x, y, z],
                        rotation: xrack_runtime::Quaternion3D::from_euler(
                            xrack_runtime::Vector3D::new(pitch, yaw, roll),
                        ),
                        scale: sy,
                    },
                )?
            } else {
                Default::default()
            };
            ids.push(p.id);
            pieces.push(Piece {
                overrides: overrides
                    .into_iter()
                    .map(|b| player_ui::BoneRotation {
                        node: b.node,
                        rotation: b.rotation,
                        weight: b.weight,
                    })
                    .collect::<Vec<_>>()
                    .into(),
                x,
                y: if imported { y + lift } else { y + 0.5 * sy },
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
                layers: motion
                    .into_iter()
                    .flat_map(|pose| pose.layers)
                    .map(|layer| player_ui::PlayerLayer {
                        clip: layer.clip,
                        time: layer.time,
                        looping: layer.looping,
                        weight: layer.weight,
                        mode: layer.mode.name().into(),
                        root_node: layer.root,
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
    fn show_hud(&mut self, ui: &mut StudioPlayer) -> io::Result<()> {
        let enabled = self.surface.publish(
            self.project.interface(),
            ui.dynamic_container("game-hud-slot"),
            &self.game.simulation.session,
            &self.project.catalog().names()[self.index],
            [ui.get_hud_w().0, ui.get_hud_h().0],
            &ui.get_ui_language(),
        )?;
        ui.set_project_hud(enabled);
        let views = self
            .game
            .simulation
            .session
            .player_views(view_size(ui))
            .into_iter()
            .map(project_view)
            .collect::<Vec<_>>();
        if ui.get_player_views() != views {
            ui.set_player_views(views);
        }
        ui.set_loading_level(self.surface.transitioning());
        ui.set_transition_alpha(self.surface.transition.opacity());
        Ok(())
    }
    fn request(&mut self, ui: &mut StudioPlayer, path: Destination) -> io::Result<()> {
        let index = self.surface.navigate(
            &mut self.game.simulation.session,
            self.project.catalog(),
            self.index,
            path,
        )?;
        if let Err(e) = self.project.preload(index) {
            self.surface.transition.cancel();
            return Err(e);
        }
        self.game.reset_frame_clock();
        self.advance_scene(ui, Duration::ZERO)
    }
    fn advance_scene(&mut self, ui: &mut StudioPlayer, delta: Duration) -> io::Result<()> {
        let ready = self.surface.transition.target().is_none_or(|(next, _)| {
            self.project.load_status(*next) != xrack_game_editor::player::LoadStatus::Pending
        });
        if let Some((index, route)) = self.surface.transition.advance(delta, ready) {
            if let Err(error) = self.switch(ui, index, Some(route)) {
                self.surface.transition.cancel();
                self.game.reset_frame_clock();
                self.surface.notice = error.to_string();
                self.show_hud(ui)?;
                return Err(error);
            }
            self.surface.transition.commit()?;
            self.preload();
            self.draw(ui)?;
        } else {
            self.show_hud(ui)?;
        }
        Ok(())
    }
    fn switch(
        &mut self,
        ui: &mut StudioPlayer,
        next: usize,
        route: Option<SceneStack>,
    ) -> io::Result<()> {
        let mut staged = self.project.start(next, &self.saves)?;
        if let Some(path) = route {
            staged
                .simulation
                .session
                .bring_players(&self.game.simulation.session, path)?;
            self.game.save()?;
        }
        if self.paused {
            staged.set_suspended(true);
        }
        let board = Self::stage(ui, &staged)?;
        if next != self.index
            && staged.simulation.session.campaign().is_some()
            && let Err(error) = staged.save()
        {
            Self::stage(ui, &self.game)?;
            return Err(error);
        }
        self.board = board;
        self.rigs.clear();
        self.grids = Default::default();
        ui.set_saved(false);
        self.stamps = Default::default();
        ui.bind_model_stamps(self.stamps.model());
        self.scenery = SceneRows::default();
        self.attach_cells = true;
        ui.bind_model_scenery(self.scenery.model());
        self.pieces = SceneRows::default();
        ui.bind_model_pieces(self.pieces.model());
        self.game = staged;
        self.index = next;
        ui.set_notice(String::new());
        Ok(())
    }
    fn hud_event(&mut self, ui: &mut StudioPlayer, event: HudAction) -> io::Result<()> {
        if !self.active || self.surface.transitioning() {
            return Ok(());
        }
        self.surface.notice.clear();
        match event {
            HudAction::Navigate(path) => return self.request(ui, path),
            HudAction::Pause(on) => {
                ui.set_paused(on);
                self.foreground(self.active, on)?;
            }
            HudAction::Save => self.command(ui, "save", 0., 0.)?,
            HudAction::Load => {
                // Loading must never persist over the requested save.
                if !self.game.has_save()? {
                    return Err(io::Error::other("No saved progress for this level"));
                }
                self.switch(ui, self.index, None)?;
            }
            event => self.game.simulation.session.hud_input(event)?,
        }
        self.draw(ui)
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
        if self.surface.transitioning() {
            if verb == "frame" && self.active {
                let elapsed = Duration::try_from_secs_f64(x.clamp(0., 0.25)).unwrap_or_default();
                self.advance_scene(ui, elapsed)?;
            }
            return Ok(());
        }
        if verb != "frame" {
            ui.set_saved(false);
            ui.set_notice(String::new());
        }
        match verb {
            "pause" | "resume" => self.foreground(self.active, verb == "pause")?,
            "frame" if self.active && !self.paused => {
                self.game
                    .simulation
                    .session
                    .audio_mode(xrack_game_editor::play::AudioMode::Device);
                self.game.frame(self.start.elapsed())?;
                if self.game.take_redraw() {
                    self.draw(ui)?;
                } else if self.project.interface().settings().is_some() {
                    self.show_hud(ui)?;
                }
            }
            "choice-yes" | "choice-no" if self.active && !self.paused => {
                self.game.simulation.session.choose_dialogue(
                    x as u32,
                    z as u32,
                    verb == "choice-yes",
                )?;
                self.draw(ui)?;
            }
            "aim" if self.active && !self.paused => {
                let aspect = ui.get_aspect();
                let view = self
                    .game
                    .simulation
                    .session
                    .follow_view([aspect, 1.])
                    .ok_or_else(|| io::Error::other("Missing follow camera"))?;
                let target = scenery::pick_view_ground(
                    &self.game.simulation.session.scene,
                    view,
                    [x * aspect, z],
                )?;
                self.game.move_to(target)?;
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
                ui.set_saved(true);
            }
            "next" if self.active && !self.paused => {
                let next = self.project.catalog().next(self.index, 1);
                self.request(
                    ui,
                    Destination::Replace(self.project.catalog().names()[next].clone()),
                )?;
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
    let board = Play::stage(&mut ui, &game)?;
    let scenery = SceneRows::default();
    ui.bind_model_scenery(scenery.model());
    let pieces = SceneRows::default();
    ui.bind_model_pieces(pieces.model());
    let stamps = SceneRows::default();
    ui.bind_model_stamps(stamps.model());
    let mut play = Play {
        grids: Default::default(),
        rigs: Default::default(),
        stamps,
        board,
        pieces,
        scenery,
        attach_cells: true,
        oak: mesh::model(Species::Oak, false)?,
        project,
        saves,
        index,
        surface: GameSurface::default(),
        game,
        start: Instant::now(),
        active: true,
        paused: false,
    };
    play.draw(&mut ui)?;
    play.preload();
    let play = Rc::new(RefCell::new(play));
    let owner = Rc::downgrade(&play);
    let window = ui.as_weak();
    play.borrow_mut().surface.bind(move |event| {
        let (Some(play), Some(mut ui)) = (owner.upgrade(), window.upgrade()) else {
            return;
        };
        let Ok(mut host) = play.try_borrow_mut() else {
            return;
        };
        if let Err(e) = host.hud_event(&mut ui, event) {
            ui.set_notice(e.to_string());
            host.surface.notice = e.to_string();
            if let Err(e) = host.show_hud(&mut ui) {
                ui.set_notice(e.to_string());
            }
        }
    });
    play.borrow_mut().show_hud(&mut ui)?;
    let state = play.clone();
    let mut scope = SceneScope::new();
    let resized = play.clone();
    scope.keep(
        ui.presentation_changed()
            .connect_component(ui.as_weak(), move |ui, _| {
                if let Ok(mut owner) = resized.try_borrow_mut()
                    && let Err(error) = owner.show_hud(ui)
                {
                    ui.set_notice(error.to_string());
                }
            }),
    );
    let owner = play.clone();
    scope.keep(ui.seat_aim().connect_component(
        ui.as_weak(),
        move |ui, (actor, u, v, projected)| {
            let mut host = owner.borrow_mut();
            if host.active
                && !host.paused
                && !host.surface.transitioning()
                && let Err(e) = host.game.simulation.session.direct_view(
                    *actor as u32,
                    view_size(ui),
                    [*u, *v],
                    *projected,
                )
            {
                ui.set_notice(e.to_string());
            }
        },
    ));
    let touch = play.clone();
    scope.keep(ui.input_action().connect(move |(name, down)| {
        if touch.borrow().surface.transitioning() {
            return;
        }
        touch
            .borrow_mut()
            .game
            .simulation
            .session
            .input_action(name, *down);
    }));
    let stick = play.clone();
    scope.keep(ui.input_stick().connect(move |(x, z)| {
        if stick.borrow().surface.transitioning() {
            return;
        }
        stick
            .borrow_mut()
            .game
            .simulation
            .session
            .input_stick([*x, *z]);
    }));
    let keyboard = play.clone();
    ui.on_input_key(move |key, down| {
        let mut host = keyboard.borrow_mut();
        !host.surface.transitioning() && host.game.simulation.session.input_key(&key, down)
    });
    let controller = play.clone();
    scope.keep(
        ui.input_pad()
            .connect(move |(device, connected, left, right, buttons)| {
                if *connected && controller.borrow().surface.transitioning() {
                    return;
                }
                controller
                    .borrow_mut()
                    .game
                    .simulation
                    .session
                    .input_gamepad(xrack_runtime::GamepadEvent {
                        device: *device,
                        connected: *connected,
                        left_stick: *left,
                        right_stick: *right,
                        buttons: *buttons,
                        ..Default::default()
                    });
            }),
    );
    let focus = play.clone();
    scope.keep(ui.release_inputs().connect(move |_| {
        focus.borrow_mut().game.simulation.session.release_inputs();
    }));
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
fn view_size(ui: &StudioPlayer) -> [u32; 2] {
    [ui.get_hud_w().0, ui.get_canvas_height().0].map(|v| v.round().max(1.) as u32)
}
