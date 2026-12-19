//! Ironwood project adapter. A Studio document is the only editable source.
//! Both seats project one running Battle, never two independently ticking copies.
use xrack_game_editor as studio;
mod authoring;
mod network;
use crate::BRUSHES;
use crate::{
    Arena, Bot, Ironwood, Landscape, PublishedFigures, balance,
    battle::{Battle, Pos},
    duel::Seat,
    heroes,
    link::Event,
    maps,
    skirmish::Side,
};
use authoring::{replace, shift};
pub use network::duel;
use std::{cell::RefCell, collections::BTreeMap, io, rc::Rc, time::Instant};
use studio::{GameViewport, Studio, ViewportEdit};
use xrack_ecs::{Entity, Inspection};
use xrack_game::map::WorldMap;
use xrack_runtime::{Component, DynamicChildren, SceneScope};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Edit,
    Simulate,
    Play,
}

struct Match {
    authored: Option<crate::authored::Runner>,
    game: Battle,
    other: Seat,
    east: bool,
    mode: Mode,
    selected: Option<Entity>,
    origins: BTreeMap<Entity, (u32, Side)>,
    handles: BTreeMap<Entity, i64>,
    serial: i64,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

impl Match {
    fn new(map: &WorldMap, mode: Mode, assets: Rc<studio::assets::Assets>) -> io::Result<Self> {
        let scenario = maps::Scenario::new(map.clone())?;
        let mut game = Battle::from_layout(1, Arena::Custom, Bot::Normal, Some(scenario));
        game.set_houses(Default::default());
        let origins = crate::authoring_origins(&game, map);
        let authored = crate::authored::Runner::new(&mut game, assets)?;
        if mode == Mode::Edit {
            game.blue.vision.reveal_for_editing();
            game.red.vision.reveal_for_editing();
            game.picked.clear();
            game.focus = None;
        }
        let selected = game.picked.first().copied();
        let mut other = Seat::assistant(&game, Side::East);
        other.observe(&game);
        Ok(Self {
            authored,
            game,
            other,
            east: false,
            mode,
            selected,
            origins,
            handles: BTreeMap::new(),
            serial: 0,
        })
    }
    fn with_seat<T>(&mut self, east: bool, f: impl FnOnce(&mut Battle) -> T) -> T {
        if east {
            self.other.exchange(&mut self.game);
        }
        let value = f(&mut self.game);
        if east {
            self.other.exchange(&mut self.game);
        }
        value
    }
    fn input(&mut self, code: &str, a: Pos, b: Pos) {
        if self.mode != Mode::Play || matches!(code, "match" | "houses" | "configure" | "restart") {
            return;
        }
        let Some(event) = Event::input(code, a, b) else {
            return;
        };
        self.selected = self.with_seat(self.east, |game| {
            event.apply(game);
            game.picked.first().copied().or(game.inspected)
        });
    }
    fn advance(&mut self, steps: u32) -> io::Result<()> {
        for _ in 0..steps {
            crate::authored::event(&mut self.game, &mut self.authored, Event::Step)?;
            self.other.observe(&self.game);
        }
        self.selected = self.selected.filter(|&id| self.game.unit(id).is_some());
        Ok(())
    }
    fn focus(&mut self, map: &WorldMap, id: Option<u32>, center: bool) {
        let Some(point) = id.and_then(|id| map.objects.iter().find(|o| o.id == id)) else {
            return;
        };
        let actor = self
            .origins
            .iter()
            .find_map(|(&entity, &key)| (key == (point.id, Side::West)).then_some(entity));
        self.selected = actor;
        self.game.picked.clear();
        self.game.inspected = None;
        self.game.focus = None;
        if let Some(entity) = actor
            && let Some(unit) = self.game.unit(entity)
        {
            let kind = unit.kind;
            if kind.friendly() {
                self.game.picked.push(entity);
                self.game.focus = Some(kind);
                self.game.sync_hero();
            } else {
                self.game.inspected = Some(entity);
            }
        }
        if center {
            self.game.center(maps::position(point));
        }
    }
    fn roster(&mut self, ui: &mut Studio) {
        if self.mode == Mode::Edit {
            if !ui.get_game_actors().is_empty() {
                ui.set_game_actors(vec![]);
            }
            return;
        }
        self.handles.retain(|id, _| self.game.world.contains(*id));
        let side = if self.east { Side::East } else { Side::West };
        let mut rows = Vec::new();
        for (entity, unit) in self.game.units() {
            if !side.owns(unit.kind) || unit.hp <= 0 {
                continue;
            }
            let key = *self.handles.entry(entity).or_insert_with(|| {
                self.serial += 1;
                self.serial
            });
            rows.push(studio::Entry {
                key,
                slot: rows.len() as i64,
                chosen: Some(entity) == self.selected,
                label: format!(
                    "#{key}   {}",
                    unit.kind.name().rsplit(" · ").next().unwrap_or_default()
                ),
            });
        }
        if ui.get_game_actors() != rows {
            ui.set_game_actors(rows);
        }
    }

    fn choose(&mut self, key: i64) -> io::Result<()> {
        let entity = self
            .handles
            .iter()
            .find_map(|(id, n)| (*n == key).then_some(*id))
            .ok_or_else(|| invalid("Expired entity"))?;
        self.with_seat(self.east, |game| {
            let pos = game
                .world
                .get::<Pos>(entity)
                .copied()
                .ok_or_else(|| invalid("Expired position"))?;
            let kind = game
                .unit(entity)
                .filter(|u| u.kind.friendly() && u.hp > 0)
                .ok_or_else(|| invalid("Unavailable actor"))?
                .kind;
            game.picked = vec![entity];
            game.inspected = None;
            game.focus = Some(kind);
            game.sync_hero();
            game.center(pos);
            Ok::<_, io::Error>(())
        })?;
        self.selected = Some(entity);
        Ok(())
    }

    fn inspect(&self, ui: &mut Studio) {
        let game = &self.game;
        ui.set_game_mode(self.mode as i64);
        ui.set_game_paused(game.paused || !game.result.is_empty());
        ui.set_game_tick(game.tick.into());
        ui.set_game_count(game.units().count() as i64);
        ui.set_game_east(self.east);
        let side = if self.east { Side::East } else { Side::West };
        let faction = game.faction(side);
        ui.set_game_gold(faction.gold.into());
        ui.set_game_wood(faction.stock.into());
        let unit = self.selected.and_then(|id| game.unit(id));
        ui.set_game_health(unit.map_or(0, |u| u.hp.into()));
        ui.set_game_limit(unit.map_or(0, |u| u.kind.max_hp().into()));
        ui.set_game_unit(unit.map_or_else(String::new, |u| u.kind.name().into()));
        ui.set_game_origin(
            self.selected
                .is_some_and(|id| self.origins.contains_key(&id))
                && unit.is_some_and(|u| u.kind.mobile()),
        );
        ui.set_game_order(
            self.selected
                .and_then(|id| {
                    let p = game.world.get::<Pos>(id)?;
                    let u = game.unit(id)?;
                    use crate::battle::Order::*;
                    let order = match u.order {
                        Idle => "Idle",
                        Halt => "Stop",
                        Hold => "Hold",
                        Patrol(..) => "Patrol",
                        Follow(_) => "Follow",
                        Move(_) => "Move",
                        AttackMove(_) => "Attack move",
                        Focus(_) => "Attack",
                        Harvest(_) => "Harvest",
                        Build(_) => "Build",
                        Loot(_) => "Collect",
                    };
                    Some(format!("X {:.1}   Z {:.1}   ·   {order}", p.0, p.1))
                })
                .unwrap_or_default(),
        );
    }
}

/// Dropping a viewport disconnects signals and releases its mounted element.
struct Screen {
    slot: Rc<DynamicChildren>,
    handle: i64,
    _scope: SceneScope,
    landscape: Landscape,
    figures: PublishedFigures,
}
impl Drop for Screen {
    fn drop(&mut self) {
        self.slot.remove(self.handle);
    }
}
impl Screen {
    fn mount(ui: &Studio, session: &Rc<RefCell<Match>>, observer: bool) -> io::Result<Self> {
        let id = if observer {
            "observer-slot"
        } else {
            "player-slot"
        };
        let slot = ui
            .dynamic_container(id)
            .ok_or_else(|| invalid("Missing embedded player slot"))?;
        #[cfg(feature = "live-ui")]
        let mut child = Ironwood::try_new().map_err(io::Error::other)?;
        #[cfg(not(feature = "live-ui"))]
        let mut child = Ironwood::new();
        let context = xrack_runtime::LocaleContext::default();
        context
            .set_locale(&ui.get_ui_language())
            .map_err(io::Error::other)?;
        child.set_locale_context(context);
        child.set_hosted(true);
        child.set_playing(false);
        child.set_profiling_allowed(false);
        let mut scope = SceneScope::new();
        if !observer {
            let state = Rc::downgrade(session);
            let host = ui.as_weak();
            scope.keep(child.issue().connect_component(
                child.as_weak(),
                move |player, (code, x, y, tx, ty)| {
                    if let Some(session) = state.upgrade()
                        && let Ok(mut state) = session.try_borrow_mut()
                    {
                        state.input(code, Pos(*x, *y), Pos(*tx, *ty));
                        let east = state.east;
                        state.with_seat(east, |game| game.draw(player));
                        if let Some(mut ui) = host.upgrade() {
                            state.roster(&mut ui);
                            state.inspect(&mut ui);
                        }
                    }
                },
            ));
        }
        let weak = child.as_weak();
        let handle = slot.mount(child, weak);
        Ok(Self {
            slot,
            handle,
            _scope: scope,
            landscape: Landscape::default(),
            figures: PublishedFigures::default(),
        })
    }
    fn sample(&self, ui: &mut Studio, tick: u32) {
        if let Some(mut player) = self.slot.get::<Ironwood>(self.handle) {
            ui.set_game_version(player.source_generation() as i64);
            ui.set_game_hot(cfg!(feature = "live-ui"));
            if ui.get_game_profile() {
                let stats = player.get_view_sample();
                if stats.valid {
                    ui.set_game_draws(stats.draw_calls);
                    ui.set_game_gpu(if stats.gpu_valid && !stats.gpu_truncated {
                        stats.gpu_nanos / 1000
                    } else {
                        -1
                    });
                }
            }
            player.set_sample_ticket(if ui.get_game_profile() {
                1 + i64::from(tick / 4)
            } else {
                0
            });
        }
    }
    fn assets(&self, ui: &mut Studio) {
        let Some(player) = self.slot.get::<Ironwood>(self.handle) else {
            return;
        };
        let commands = player.get_command_art();
        let legends = player.get_hero_art();
        let tiles = [
            ("wood", 15, false),
            ("mine", 14, false),
            ("chest", 3, false),
            ("hero", 0, true),
            ("tower", 11, false),
            ("mystic", 10, false),
        ];
        ui.set_game_assets(
            tiles
                .into_iter()
                .enumerate()
                .filter_map(|(slot, (name, icon, hero))| {
                    let key = PALETTE.iter().position(|&k| k == name)?;
                    Some(studio::GameAsset {
                        slot: slot as i64,
                        key: key as i64,
                        title: maps::label(name).rsplit(" · ").next()?.to_owned(),
                        art: if hero {
                            legends.clone()
                        } else {
                            commands.clone()
                        },
                        sx: (icon % 4) * 313 + 6,
                        sy: (icon / 4) * 313 + 6,
                        span: 301,
                    })
                })
                .collect(),
        );
    }
    fn present(&mut self, alpha: f64) {
        if self.figures.sample_phase != alpha
            && let Some(mut player) = self.slot.get::<Ironwood>(self.handle)
            && player.get_smooth_motion()
        {
            self.figures.sample(&mut player, alpha);
        }
    }
    fn render(
        &mut self,
        state: &mut Match,
        observer: bool,
        hud: bool,
        smooth: bool,
    ) -> io::Result<()> {
        let mut player = self
            .slot
            .get::<Ironwood>(self.handle)
            .ok_or_else(|| invalid("Released player"))?;
        player.set_scene_only(!hud);
        player.set_smooth_motion(smooth);
        if let Some(runner) = &state.authored {
            runner.present(&state.game, &mut self.figures);
        }
        state.with_seat(state.east != observer, |game| {
            self.landscape.update(game, &mut player);
            game.draw_updates(&mut player, Some(&mut self.figures));
        });
        Ok(())
    }
}

struct Session {
    state: Rc<RefCell<Match>>,
    screen: Screen,
    observer: Option<Screen>,
    hud: bool,
    speed: u32,
    peak: i64,
}
impl Session {
    fn new(
        ui: &Studio,
        map: &WorldMap,
        mode: Mode,
        assets: Rc<studio::assets::Assets>,
    ) -> io::Result<Self> {
        let state = Rc::new(RefCell::new(Match::new(map, mode, assets)?));
        let screen = Screen::mount(ui, &state, false)?;
        Ok(Self {
            state,
            screen,
            observer: None,
            hud: mode == Mode::Play,
            speed: 1,
            peak: 0,
        })
    }
    fn publish(&mut self, ui: &mut Studio) -> io::Result<()> {
        let mut state = self.state.borrow_mut();
        let smooth = state.mode != Mode::Edit
            && !state.game.paused
            && state.game.result.is_empty()
            && self.speed == 1;
        self.screen.render(&mut state, false, self.hud, smooth)?;
        if let Some(observer) = &mut self.observer {
            observer.render(&mut state, true, self.hud, smooth)?;
        }
        self.screen.sample(ui, state.game.tick);
        if ui.get_game_profile() {
            let timings = state.game.simulation.timings();
            ui.set_game_systems(timings.len() as i64);
            if let Some(s) = timings.iter().max_by_key(|s| s.elapsed) {
                ui.set_game_slowest(s.name.into());
                ui.set_game_largest(s.elapsed.as_micros() as i64);
            }
        }
        state.roster(ui);
        state.inspect(ui);
        ui.set_game_split(self.observer.is_some());
        ui.set_game_hud(self.hud);
        ui.set_game_speed(self.speed.into());
        ui.set_game_peak_us(self.peak);
        Ok(())
    }
    fn tick(&mut self, ui: &mut Studio, step: bool) -> io::Result<()> {
        let start = Instant::now();
        {
            let mut state = self.state.borrow_mut();
            if state.mode == Mode::Edit {
                return Err(invalid("Start simulation first"));
            }
            if step {
                state.game.paused = false;
            }
            state.advance(if step { 1 } else { self.speed })?;
            if step {
                state.game.paused = true;
            }
        }
        self.publish(ui)?;
        let cost = start.elapsed().as_micros().min(i64::MAX as u128) as i64;
        self.peak = self.peak.max(cost);
        ui.set_game_cost_us(cost);
        ui.set_game_peak_us(self.peak);
        Ok(())
    }
}

#[derive(Default)]
pub struct Workspace {
    assets: Rc<studio::assets::Assets>,
    session: Option<Session>,
    source: Option<WorldMap>,
    selected: Option<u32>,
    armed: Option<usize>,
    brush: usize,
    skill: usize,
    mission: usize,
    pair: Option<studio::LaunchPlayer>,
    edit_camera: Option<(Pos, f64)>,
    edit_view: Option<(bool, bool, bool)>,
}
impl Workspace {
    pub fn with_assets(mut self, assets: Rc<studio::assets::Assets>) -> Self {
        self.assets = assets;
        self
    }
    pub fn with_duel(pair: studio::LaunchPlayer) -> Self {
        Self {
            pair: Some(pair),
            ..Self::default()
        }
    }
    pub fn new() -> Self {
        Self::default()
    }
}

pub use crate::PALETTE;

impl Workspace {
    fn reset(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        selected: Option<u32>,
        mode: Mode,
    ) -> io::Result<()> {
        let mut next = Session::new(ui, map, mode, self.assets.clone())?;
        let current = self.session.as_ref().map(|s| s.state.borrow());
        let previous = current.as_ref().map(|m| m.mode);
        if let Some(state) = current.as_ref().filter(|s| s.mode == Mode::Edit) {
            self.edit_camera = Some((state.game.pan, state.game.zoom));
            self.edit_view = Some((
                ui.get_game_view(),
                ui.get_game_expanded(),
                ui.get_game_hud(),
            ));
        }
        drop(current);
        let camera = self.edit_camera;
        let restore = mode == Mode::Edit && previous.is_some_and(|m| m != Mode::Edit);
        if mode == Mode::Edit {
            next.hud = self.edit_view.is_some_and(|v| v.2);
        }
        if mode == Mode::Edit {
            let mut state = next.state.borrow_mut();
            if let Some((pan, zoom)) = camera {
                state.game.pan = pan;
                state.game.zoom = zoom;
            }
            state.focus(map, selected, camera.is_none());
        }
        ui.set_game_profile(false);
        ui.set_game_slowest("—".into());
        ui.set_game_largest(0);
        ui.set_game_systems(0);
        ui.set_game_draws(-1);
        ui.set_game_gpu(-1);
        ui.set_game_armed(-1);
        if mode == Mode::Edit {
            next.screen.assets(ui);
        }
        next.publish(ui)?;
        if mode == Mode::Play
            && let Some(mut player) = next.screen.slot.get::<Ironwood>(next.screen.handle)
        {
            player.invoke_request_input();
        }
        self.session = Some(next);
        self.source = Some(map.clone());
        self.selected = selected;
        self.armed = None;
        ui.set_game_problem(String::new());
        ui.set_game_cost_us(0);
        if restore && let Some((show, full, _)) = self.edit_view {
            ui.set_game_view(show);
            ui.set_game_expanded(full);
        } else {
            ui.set_game_view(true);
        }
        if mode != Mode::Edit {
            ui.set_game_tool(0);
        }
        Ok(())
    }
}

impl GameViewport for Workspace {
    fn sync(&mut self, ui: &mut Studio, map: &WorldMap, selected: Option<u32>) -> io::Result<()> {
        self.controls(ui, map);
        if ui.get_game_mode() != 0 {
            return Ok(());
        }
        if self.source.as_ref() != Some(map) || self.session.is_none() {
            let view = ui.get_game_view();
            let result = self.reset(ui, map, selected, Mode::Edit);
            ui.set_game_view(view);
            if result.is_err() {
                self.session = None;
                self.source = None;
                ui.set_game_view(false);
            }
            return result;
        }
        if self.selected != selected
            && let Some(session) = &mut self.session
        {
            session.state.borrow_mut().focus(map, selected, true);
            self.selected = selected;
            session.publish(ui)?;
        }
        Ok(())
    }

    fn command(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        selected: Option<u32>,
        action: &str,
        args: [f64; 4],
    ) -> io::Result<ViewportEdit> {
        use ViewportEdit::Display;
        if action == "pie-pair" {
            balance::validate(map)?;
            (self
                .pair
                .as_ref()
                .ok_or_else(|| invalid("Local multiplayer unavailable"))?)(map)?;
            return Ok(Display);
        }
        if !args
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
        {
            return Err(invalid("Invalid viewport input"));
        }
        let mode = self
            .session
            .as_ref()
            .map_or(Mode::Edit, |s| s.state.borrow().mode);
        match action {
            "play" | "pie-stop" | "pie-reset" | "pie-sim"
                if action != "pie-sim" || mode == Mode::Edit =>
            {
                let next = match action {
                    "play" => Mode::Play,
                    "pie-sim" => Mode::Simulate,
                    "pie-reset" => mode,
                    _ => Mode::Edit,
                };
                self.reset(ui, map, selected, next)?;
                return Ok(Display);
            }
            "pie-drop" | "pie-drag" => return self.gesture(ui, map, selected, action, args),
            "pie-arm" | "pie-clear" | "pie-brush" | "pie-skill" | "pie-goal"
                if mode == Mode::Edit =>
            {
                self.armed = None;
                match action {
                    "pie-arm" => {
                        self.armed = Some(args[0] as usize);
                        ui.set_game_tool(0);
                    }
                    "pie-brush" => self.brush = (self.brush + 1) % BRUSHES.len(),
                    "pie-skill" => self.skill = (self.skill + 1) % heroes::SKILLS.len(),
                    "pie-goal" => {
                        self.mission = (self.mission + 1) % map.scene.missions.len().max(1)
                    }
                    _ => {}
                }
                ui.set_game_armed(self.armed.map_or(-1, |value| value as i64));
                self.controls(ui, map);
                return Ok(Display);
            }
            "pie-add" | "pie-type" | "pie-delete" | "pie-target" | "pie-pay" | "pie-mana"
            | "pie-cd" | "pie-defaults"
                if mode == Mode::Edit =>
            {
                return self.edit_rules(ui, map, selected, action, args[0]);
            }
            _ => {}
        }
        let session = self
            .session
            .as_mut()
            .ok_or_else(|| invalid("Invalid game scene"))?;
        match action {
            "pie-present" => {
                if mode != Mode::Edit
                    && !ui.get_game_paused()
                    && session.speed == 1
                    && args[0] >= 0.
                {
                    let alpha = crate::display_fraction(args[0]);
                    session.screen.present(alpha);
                    if let Some(observer) = &mut session.observer {
                        observer.present(alpha);
                    }
                }
                return Ok(Display);
            }
            "pie-step" | "pie-tick" => {
                session.tick(ui, action == "pie-step")?;
                return Ok(Display);
            }
            "pie-actor" if mode != Mode::Edit => {
                session.state.borrow_mut().choose(args[0] as i64)?
            }
            "pie-profile" if mode != Mode::Edit => {
                let on = !ui.get_game_profile();
                ui.set_game_profile(on);
                ui.set_game_draws(-1);
                ui.set_game_gpu(-1);
                session.state.borrow_mut().game.simulation.set_profiling(on);
            }
            "pie-locale" => {
                for screen in std::iter::once(&session.screen).chain(session.observer.iter()) {
                    if let Some(player) = screen.slot.get::<Ironwood>(screen.handle) {
                        let locale = xrack_runtime::LocaleContext::default();
                        locale
                            .set_locale(&ui.get_ui_language())
                            .map_err(io::Error::other)?;
                        player.set_locale_context(locale);
                    }
                }
            }
            "pie-hud" => session.hud = !session.hud,
            "pie-split" if mode != Mode::Edit => {
                ui.set_game_expanded(session.observer.is_none());
                session.observer = if session.observer.is_some() {
                    None
                } else {
                    Some(Screen::mount(ui, &session.state, true)?)
                };
            }
            "pie-speed" => {
                session.speed = if session.speed == 4 {
                    1
                } else {
                    session.speed * 2
                }
            }
            _ => {
                let mut state = session.state.borrow_mut();
                let east = state.east;
                match action {
                    "pie-zoom" | "pie-pan" => state.with_seat(east, |game| {
                        game.input(
                            if action == "pie-pan" { "pan" } else { "wheel" },
                            Pos(args[0], args[1]),
                            Pos(args[2], args[3]),
                        )
                    }),
                    "pie-focus" => state.focus(map, selected, true),
                    "pie-side" if mode != Mode::Edit => {
                        state.east = !east;
                        state.selected =
                            state.with_seat(!east, |game| game.picked.first().copied());
                    }
                    "pie-sim" if mode != Mode::Edit => {
                        state.mode = if mode == Mode::Play {
                            Mode::Simulate
                        } else {
                            Mode::Play
                        };
                        session.hud = state.mode == Mode::Play;
                    }
                    "pie-pause" if mode != Mode::Edit => state.game.paused = !state.game.paused,
                    "pie-gold" | "pie-wood" if mode != Mode::Edit => {
                        let faction = if east {
                            &mut state.game.red
                        } else {
                            &mut state.game.blue
                        };
                        let v = if action == "pie-gold" {
                            &mut faction.gold
                        } else {
                            &mut faction.stock
                        };
                        *v = (*v + 50).min(10000);
                    }
                    "pie-hp" if mode != Mode::Edit => {
                        let id = state
                            .selected
                            .ok_or_else(|| invalid("Select a live unit"))?;
                        let unit = state
                            .game
                            .edit(id)
                            .ok_or_else(|| invalid("Unit no longer exists"))?;
                        if unit.kind.resource() {
                            return Err(invalid("Select a combat unit"));
                        }
                        unit.hp = unit
                            .hp
                            .saturating_add(args[0] as i32)
                            .clamp(1, unit.kind.max_hp());
                    }
                    "pie-bank" | "pie-apply" if mode != Mode::Edit && state.game.paused => {
                        if action == "pie-bank" {
                            let mut next = map.clone();
                            let id = next
                                .objects
                                .iter()
                                .find(|o| o.kind == "keep")
                                .ok_or_else(|| invalid("Missing keep"))?
                                .id;
                            let mut data = map.scene.components(id).cloned().unwrap_or_default();
                            let mut rules = balance::read(map)?
                                .ok_or_else(|| invalid("Attach IronwoodRules first"))?;
                            let team = if east {
                                &state.game.red
                            } else {
                                &state.game.blue
                            };
                            rules.gold = team.gold;
                            rules.lumber = team.stock;
                            data.insert(balance::NAME.into(), Inspection::collect(&rules).stored);
                            next.set_components(id, data)?;
                            return replace(next, Some(id), "Apply starting resources");
                        }
                        let entity = state
                            .selected
                            .ok_or_else(|| invalid("Select an authored unit"))?;
                        let &(id, side) = state
                            .origins
                            .get(&entity)
                            .ok_or_else(|| invalid("Spawned units cannot replace map objects"))?;
                        let pos = state
                            .game
                            .world
                            .get::<Pos>(entity)
                            .ok_or_else(|| invalid("Unit was removed"))?;
                        return shift(map, id, side.position(*pos), "Apply runtime position");
                    }
                    _ => return Err(invalid("Unavailable in this simulation state")),
                }
            }
        }
        session.publish(ui)?;
        Ok(Display)
    }
}
