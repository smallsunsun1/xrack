//! Shared touch player. The platform owns the event loop and keeps the
//! returned lifecycle callback alive until the window closes.
mod display;
use display::view_size;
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
    fn update_pages(&mut self, ui: &mut StudioPlayer) -> io::Result<()> {
        let focus = self.game.focus_position();
        if self.game.update_local_cells()? || self.attach_cells {
            self.publish_cells()?;
            self.attach_cells = false;
        }
        let partitioned = self.game.cell_usage().total != 0;
        ui.set_center_x(if partitioned { focus[0] } else { 0. });
        ui.set_center_z(if partitioned { focus[2] } else { 0. });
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
            "cast-slot" if self.active && !self.paused => self
                .game
                .simulation
                .session
                .cast_player_slot(x as u32, None)?,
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
    let scope = display::controls(&play, &mut ui);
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
