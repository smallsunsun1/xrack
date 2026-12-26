//! Static browser player. Only browser services and AOT factories are
//! platform-specific. The viewport and input handlers are shared with mobile.
mod display;
mod motion;
#[allow(dead_code)]
mod player_ui {
    xrack::include_modules!("viewport");
}
#[allow(dead_code, unused_imports, unused_variables, unused_mut)]
mod packaged {
    include!(env!("XRACK_GAME_MODULE"));
}
use player_ui::{
    ActorStamp, ArtLayer, AtlasSheet, FxBurst, FxLayer, Piece, PlayerView, PointLamp, StudioPlayer,
    TerrainBatch,
};
use std::{cell::RefCell, io, rc::Rc, time::Duration};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;
use xrack::web::{self, WebApp};
use xrack_game::{
    campaign::{Destination, GameSettings, Phase, SceneStack, Transition},
    combat::{Attributes, Vitals},
    effects::ParticleEffect,
    foliage::{Species, mesh},
    map::WorldMap,
    presentation::SceneRows,
    save::SceneSave,
    scene::{SceneTransform, TRANSFORM},
    scenes::SceneCatalog,
};
use xrack_game_editor::{
    GameProfile, Simulation,
    assets::Assets,
    board::{self, Board, Pose},
    dimensions,
    play::{Appearance, AudioMode, HudAction, SceneLight, Session, hud::HudFrame},
    scenery,
};
use xrack_runtime::{Color, MeshAsset3D, Point3D, SceneScope, Vector3D};
xrack_game_editor::board_projection!(AtlasSheet, ActorStamp, ArtLayer, PlayerView);

fn error(e: impl ToString) -> JsValue {
    JsValue::from_str(&e.to_string())
}
fn sound(bytes: &[u8]) -> io::Result<xrack_game::audio::SoundClip> {
    if !bytes.len().is_multiple_of(8) {
        return Err(io::Error::other("Invalid stereo PCM"));
    }
    let samples = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect::<Vec<_>>();
    xrack_game::audio::SoundClip::from_stereo(samples.into())
}

struct Project {
    assets: Rc<Assets>,
    levels: Vec<&'static [u8]>,
    catalog: SceneCatalog,
    profile: GameProfile,
    save_id: String,
    /// In private browsing mode or on quota failure, keep travel and explicit
    /// in-session loads working without claiming a durable checkpoint.
    fallback: RefCell<std::collections::BTreeMap<String, String>>,
    blocked: RefCell<std::collections::BTreeSet<String>>,
}
impl Project {
    fn open(
        assets: Assets,
        identity: &str,
        manifest: &[u8],
        settings: Option<&[u8]>,
        levels: Vec<&'static [u8]>,
    ) -> io::Result<Self> {
        let catalog = SceneCatalog::decode(manifest)?;
        if catalog.names().len() != levels.len() {
            return Err(io::Error::other("Incomplete Web scene package"));
        }
        let mut profile = GameProfile::new()?;
        profile.bind_sounds(&assets.sounds)?;
        let mut save_id = web_sys::window()
            .and_then(|w| w.location().pathname().ok())
            .and_then(|p| p.rsplit_once('/').map(|(path, _)| format!("path:{path}")))
            .unwrap_or_else(|| format!("content:{identity}"));
        if let Some(bytes) = settings {
            let settings = GameSettings::decode(bytes, &catalog)?;
            if let Some(key) = &settings.save_id {
                save_id = format!("id:{key}");
            }
            profile.configure_settings(&catalog, settings)?;
        }
        Ok(Self {
            assets: Rc::new(assets),
            catalog,
            levels,
            profile,
            save_id,
            fallback: Default::default(),
            blocked: Default::default(),
        })
    }
    fn catalog(&self) -> &SceneCatalog {
        &self.catalog
    }
    fn slot(&self, key: &str) -> String {
        format!("xrack.game.{}.{}", self.save_id, key)
    }
    fn storage(&self) -> Option<web_sys::Storage> {
        web_sys::window().and_then(|w| w.local_storage().ok().flatten())
    }
    fn saved(&self, key: &str) -> io::Result<Option<String>> {
        if let Some(value) = self.fallback.borrow().get(key) {
            return Ok(Some(value.clone()));
        }
        if self.blocked.borrow().contains(key) {
            return Ok(None);
        }
        match self.storage() {
            Some(store) => store
                .get_item(&self.slot(key))
                .map_err(|_| io::Error::other("Cannot read browser save")),
            None => Ok(None),
        }
    }
    fn save(&self, index: usize, game: &PlayerSession) -> io::Result<bool> {
        let s = &game.simulation;
        let bytes = s.session.checkpoint(s.source())?.encode()?;
        let encoded = String::from_utf8(bytes).map_err(io::Error::other)?;
        let level = &self.catalog.names()[index];
        if !self.blocked.borrow().contains(level)
            && self.storage().is_some_and(|store| {
                store
                    .set_item(&self.slot(level), &encoded)
                    .and_then(|_| store.set_item(&self.slot("@last"), level))
                    .is_ok()
            })
        {
            self.fallback.borrow_mut().remove(level);
            return Ok(true);
        }
        self.fallback.borrow_mut().insert(level.clone(), encoded);
        Ok(false)
    }
    /// Try a checkpoint on launch and on travel. Failures loading an old
    /// save must not make a destination permanently unreachable. Explicit
    /// Load still reports the original error without replacing the session.
    fn resume_or_start(&self, index: usize, ui: &mut StudioPlayer) -> io::Result<PlayerSession> {
        match self.start(index, true) {
            Ok(game) => Ok(game),
            Err(e) => {
                let fresh = self.start(index, false)?;
                self.blocked
                    .borrow_mut()
                    .insert(self.catalog.names()[index].clone());
                ui.set_notice(format!("Could not restore checkpoint. {e}"));
                Ok(fresh)
            }
        }
    }
    fn start(&self, index: usize, load: bool) -> io::Result<PlayerSession> {
        let scene = self
            .levels
            .get(index)
            .ok_or_else(|| io::Error::other("Invalid scene number"))?;
        let map = WorldMap::from_scene(scene)?;
        let level = &self.catalog.names()[index];
        let save = if load {
            self.saved(level)?
                .map(|s| SceneSave::decode(s.as_bytes()))
                .transpose()?
        } else {
            None
        };
        let mut simulation = Simulation::open_portable(
            map,
            self.assets.clone(),
            &self.profile,
            level,
            save.as_ref(),
        )?;
        if simulation
            .session
            .campaign()
            .is_some_and(|c| c.progress.route.current != *level)
        {
            return Err(io::Error::other("Saved character belongs to another scene"));
        }
        simulation.session.pause(false);
        simulation.session.audio_mode(AudioMode::Capture);
        Ok(PlayerSession { simulation })
    }
}
struct PlayerSession {
    simulation: Simulation,
}
impl PlayerSession {
    fn assets(&self) -> &Assets {
        self.simulation.assets()
    }
    fn has_skill(&self) -> bool {
        let s = &self.simulation.session;
        s.hero()
            .is_some_and(|e| s.runtime.app.world.has::<xrack_game::combat::Skill>(e))
    }
}

type Events = Rc<dyn Fn(HudAction)>;
type Publish = Box<dyn Fn(&Session, HudFrame<'_>) -> io::Result<()>>;
struct Hud {
    _slots: SceneScope,
    locale: xrack_runtime::LocaleContext,
    update: Publish,
}
#[derive(Default)]
struct Surface {
    transition: Transition,
    hud: Option<Hud>,
}
impl Surface {
    fn transitioning(&self) -> bool {
        self.transition.phase() != Phase::Running
    }
}

struct Play {
    grids: xrack_game_editor::motion::blend::Grids,
    rigs: xrack_game_editor::motion::compose::RigCache,
    stamps: SceneRows<ActorStamp, u32>,
    board: Board,
    pieces: SceneRows<Piece, u32>,
    oak: MeshAsset3D,
    project: Project,
    index: usize,
    surface: Surface,
    game: PlayerSession,
    active: bool,
    paused: bool,
    accumulator: Duration,
    audio: Vec<f32>,
}
impl Play {
    fn update_pages(&mut self, ui: &mut StudioPlayer) -> io::Result<()> {
        ui.set_center_x(0.);
        ui.set_center_z(0.);
        Ok(())
    }
    fn show_hud(&mut self, ui: &mut StudioPlayer) -> io::Result<()> {
        let session = &self.game.simulation.session;
        if let Some(hud) = &self.surface.hud {
            let language = ui.get_ui_language();
            if !language.is_empty() {
                hud.locale.set_locale(&language).map_err(io::Error::other)?;
            }
            (hud.update)(
                session,
                HudFrame {
                    level: &self.project.catalog.names()[self.index],
                    size: [ui.get_hud_w().0, ui.get_hud_h().0],
                    paused: self.paused,
                    loading: self.surface.transitioning(),
                    notice: &ui.get_notice(),
                },
            )?;
        }
        ui.set_project_hud(self.surface.hud.is_some());
        let views = session
            .player_views(display::view_size(ui))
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
    fn switch(
        &mut self,
        ui: &mut StudioPlayer,
        index: usize,
        route: Option<SceneStack>,
    ) -> io::Result<()> {
        let mut next = if route.is_some() {
            self.project.resume_or_start(index, ui)?
        } else {
            self.project.start(index, true)?
        };
        if let Some(path) = route {
            next.simulation
                .session
                .bring_players(&self.game.simulation.session, path)?;
            self.project.save(self.index, &self.game)?;
        }
        next.simulation.session.pause(self.paused);
        let board = Self::stage(ui, &next)?;
        if index != self.index
            && let Err(e) = self.project.save(index, &next)
        {
            Self::stage(ui, &self.game)?;
            return Err(e);
        }
        self.board = board;
        self.game = next;
        self.index = index;
        self.grids = Default::default();
        self.rigs.clear();
        self.accumulator = Duration::ZERO;
        self.audio.clear();
        self.stamps = Default::default();
        ui.bind_model_stamps(self.stamps.model());
        self.pieces = Default::default();
        ui.bind_model_pieces(self.pieces.model());
        ui.set_saved(false);
        Ok(())
    }
    fn action(&mut self, ui: &mut StudioPlayer, action: HudAction) -> io::Result<()> {
        if self.surface.transitioning() {
            return Ok(());
        }
        ui.set_notice(String::new());
        match action {
            HudAction::Navigate(path) => {
                let current = &self.project.catalog.names()[self.index];
                let base = SceneStack::new(current);
                let session = &mut self.game.simulation.session;
                let (route, ms) = session
                    .campaign()
                    .map_or((&base, 0), |c| (&c.progress.route, c.config.fade_ms));
                let next = self.surface.transition.request(
                    route,
                    &self.project.catalog,
                    path,
                    Duration::from_millis(ms.into()),
                )?;
                if next == self.index {
                    self.surface.transition.cancel();
                    return Ok(());
                }
                session.release_inputs();
            }
            HudAction::Pause(on) => {
                self.paused = on;
                ui.set_paused(on);
                self.game.simulation.session.pause(on);
            }
            HudAction::Save => {
                let persisted = self.project.save(self.index, &self.game)?;
                ui.set_saved(persisted);
                if !persisted {
                    ui.set_notice("Checkpoint kept in this tab only".into());
                }
            }
            HudAction::Load => {
                if self
                    .project
                    .saved(&self.project.catalog.names()[self.index])?
                    .is_none()
                {
                    return Err(io::Error::other("No saved game"));
                }
                self.switch(ui, self.index, None)?;
            }
            other => self.game.simulation.session.hud_input(other)?,
        }
        self.draw(ui)
    }
    fn frame(&mut self, ui: &mut StudioPlayer, delta: f64) -> io::Result<()> {
        if !self.active || !delta.is_finite() {
            return Ok(());
        }
        let delta = delta.clamp(0., 0.25);
        if self.surface.transitioning() {
            if let Some((index, route)) = self
                .surface
                .transition
                .advance(Duration::from_secs_f64(delta), true)
            {
                if let Err(e) = self.switch(ui, index, Some(route)) {
                    self.surface.transition.cancel();
                    return Err(e);
                }
                self.surface.transition.commit()?;
            }
            return self.draw(ui);
        }
        if self.paused {
            return Ok(());
        }
        let s = &mut self.game.simulation.session;
        use xrack_game::GameSession;
        let clock = s.clock();
        let plan = xrack_game::session::FramePlan::player(
            clock,
            self.accumulator,
            Duration::from_secs_f64(delta),
        )
        .map_err(io::Error::other)?;
        for _ in 0..plan.steps {
            if !xrack_game::play::Realtime::pulse(s).map_err(io::Error::other)? {
                continue;
            }
            if self.audio.len() + 2 * s.audio_frames().len() > 48000 {
                self.audio.clear();
            }
            self.audio
                .extend_from_slice(s.audio_frames().as_flattened());
        }
        self.accumulator = plan.remainder;
        s.present(self.accumulator.as_secs_f64() / clock.delta.as_secs_f64());
        self.game.simulation.resample();
        self.draw(ui)
    }
    fn command(&mut self, ui: &mut StudioPlayer, verb: &str, x: f64, z: f64) -> io::Result<()> {
        match verb {
            "frame" => return self.frame(ui, x),
            "pause" | "resume" => return self.action(ui, HudAction::Pause(verb == "pause")),
            "save" => return self.action(ui, HudAction::Save),
            "next" => {
                let index = self.project.catalog.next(self.index, 1);
                let name = self.project.catalog.names()[index].clone();
                return self.action(ui, HudAction::Navigate(Destination::Replace(name)));
            }
            _ if self.paused || self.surface.transitioning() => return Ok(()),
            "cast" => self.game.simulation.session.cast()?,
            "cast-slot" => self
                .game
                .simulation
                .session
                .cast_player_slot(x as u32, None)?,
            "choice-yes" | "choice-no" => self.game.simulation.session.choose_dialogue(
                x as u32,
                z as u32,
                verb == "choice-yes",
            )?,
            "move" | "aim" => {
                let session = &mut self.game.simulation.session;
                let target = if verb == "move" {
                    scenery::pick_ground(&session.scene, [x, z], ui.get_side_view())?
                } else {
                    let aspect = ui.get_aspect();
                    let view = session
                        .follow_view([aspect, 1.])
                        .ok_or_else(|| io::Error::other("Missing follow camera"))?;
                    scenery::pick_view_ground(&session.scene, view, [x * aspect, z])?
                };
                self.game.simulation.move_to(target)?;
            }
            _ => return Err(io::Error::other("Unknown viewport command")),
        }
        self.draw(ui)
    }
}

#[wasm_bindgen]
pub struct BrowserPlayer {
    app: WebApp,
    state: Rc<RefCell<Play>>,
    ui: xrack_runtime::WeakComponent<StudioPlayer>,
    _scope: SceneScope,
}
#[wasm_bindgen]
impl BrowserPlayer {
    pub fn durable(&self) -> bool {
        let p = self.state.borrow();
        let key = &p.project.catalog.names()[p.index];
        let stored = p.project.storage().is_some()
            && !p.project.blocked.borrow().contains(key)
            && !p.project.fallback.borrow().contains_key(key);
        stored
    }
    pub fn backend(&self) -> String {
        self.app.backend()
    }
    pub fn level(&self) -> String {
        let p = self.state.borrow();
        p.project.catalog.names()[p.index].clone()
    }
    pub fn tick(&self) -> u64 {
        self.state.borrow().game.simulation.tick()
    }
    pub fn position(&self) -> Vec<f64> {
        let p = self.state.borrow();
        let s = &p.game.simulation.session;
        s.local_actor()
            .or_else(|| s.hero())
            .and_then(|e| s.runtime.app.world.get::<xrack_game::map::Placement>(e))
            .and_then(|p| s.position(p.id))
            .map(Vec::from)
            .unwrap_or_default()
    }
    pub fn navigate(&self, level: String) -> Result<(), JsValue> {
        self.dispatch(HudAction::Navigate(Destination::Replace(level)))
    }
    pub fn save(&self) -> Result<(), JsValue> {
        self.dispatch(HudAction::Save)
    }
    pub fn load(&self) -> Result<(), JsValue> {
        self.dispatch(HudAction::Load)
    }
    pub fn pause(&self, on: bool) -> Result<(), JsValue> {
        self.dispatch(HudAction::Pause(on))
    }
    pub fn key(&self, name: &str, down: bool) -> bool {
        let mut play = self.state.borrow_mut();
        play.active
            && !play.paused
            && !play.surface.transitioning()
            && play.game.simulation.session.input_key(name, down)
    }
    pub fn set_active(&self, on: bool) {
        let mut p = self.state.borrow_mut();
        p.active = on;
        if !on {
            p.audio.clear();
            p.game.simulation.session.release_inputs();
        }
        if let Some(mut ui) = self.ui.upgrade() {
            ui.set_active(on);
        }
        self.app.request_redraw();
    }
    pub fn take_audio(&self) -> Vec<f32> {
        std::mem::take(&mut self.state.borrow_mut().audio)
    }
}
impl BrowserPlayer {
    fn dispatch(&self, action: HudAction) -> Result<(), JsValue> {
        let mut ui = self.ui.upgrade().ok_or_else(|| error("Player closed"))?;
        self.state
            .borrow_mut()
            .action(&mut ui, action)
            .map_err(error)?;
        self.app.request_redraw();
        Ok(())
    }
}
#[wasm_bindgen]
pub async fn start(canvas: HtmlCanvasElement, first: &str) -> Result<BrowserPlayer, JsValue> {
    console_error_panic_hook::set_once();
    let project = packaged::load().map_err(error)?;
    let index = if first.is_empty() {
        project
            .saved("@last")
            .ok()
            .flatten()
            .and_then(|key| project.catalog.index_of(&key).ok())
            .unwrap_or(project.catalog.entry())
    } else {
        project.catalog.index_of(first).map_err(error)?
    };
    let mut ui = StudioPlayer::new();
    let game = project.resume_or_start(index, &mut ui).map_err(error)?;
    let board = Play::stage(&mut ui, &game).map_err(error)?;
    let stamps = SceneRows::default();
    ui.bind_model_stamps(stamps.model());
    let pieces = SceneRows::default();
    ui.bind_model_pieces(pieces.model());
    let mut play = Play {
        grids: Default::default(),
        rigs: Default::default(),
        board,
        pieces,
        stamps,
        project,
        index,
        game,
        oak: mesh::model(Species::Oak, false).map_err(error)?,
        active: true,
        paused: false,
        accumulator: Duration::ZERO,
        audio: vec![],
        surface: Surface::default(),
    };
    play.draw(&mut ui).map_err(error)?;
    let state = Rc::new(RefCell::new(play));
    let owner = Rc::downgrade(&state);
    let window = ui.as_weak();
    let events: Events = Rc::new(move |action| {
        if let (Some(play), Some(mut view)) = (owner.upgrade(), window.upgrade())
            && let Ok(mut play) = play.try_borrow_mut()
            && let Err(e) = play.action(&mut view, action)
        {
            view.set_notice(e.to_string());
        }
    });
    let hud = packaged::mount_hud(&mut ui, events).map_err(error)?;
    state.borrow_mut().surface.hud = hud;
    state.borrow_mut().show_hud(&mut ui).map_err(error)?;
    let scope = display::controls(&state, &mut ui);
    let handle = ui.as_weak();
    let opts = web::Options {
        fonts: vec![(epaint_default_fonts::HACK_REGULAR.to_vec(), 0)],
        ..Default::default()
    };
    let app = web::mount(canvas, ui, opts).await?;
    Ok(BrowserPlayer {
        app,
        state,
        ui: handle,
        _scope: scope,
    })
}
