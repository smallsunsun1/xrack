//! The host owns the ECS between steps. During a step the worker owns it
//! exclusively and rendering continues from the last published model.
use super::{Battle, Rc, RefCell};
use std::io;
#[cfg(not(target_family = "wasm"))]
use xrack_game::simulation::{SimulationThread, SubmitError};

type Local = Rc<RefCell<Battle>>;

pub(super) struct Player {
    local: Option<Local>,
    #[cfg(not(target_family = "wasm"))]
    worker: Option<SimulationThread<Box<Battle>, Box<Battle>>>,
    #[cfg(not(target_family = "wasm"))]
    disabled: bool,
}

impl Player {
    pub(super) fn new(game: Local) -> Self {
        Self {
            local: Some(game),
            #[cfg(not(target_family = "wasm"))]
            worker: None,
            #[cfg(not(target_family = "wasm"))]
            disabled: false,
        }
    }

    pub(super) fn ready(&self) -> Option<&Local> {
        self.local.as_ref()
    }

    /// Shared Studio handles must always point at the same local ECS.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn start(&mut self) -> bool {
        if self.disabled
            || !self
                .local
                .as_ref()
                .is_some_and(|g| Rc::strong_count(g) == 1)
        {
            return false;
        }
        if self.worker.is_none() {
            match SimulationThread::spawn(std::num::NonZeroUsize::MIN, || {
                Ok(|mut game: Box<Battle>| {
                    game.step();
                    game
                })
            }) {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => {
                    eprintln!("Ironwood will step on the window thread: {error}");
                    self.disabled = true;
                    return false;
                }
            }
        }
        let (Some(worker), Some(owner)) = (self.worker.as_mut(), self.local.take()) else {
            return false;
        };
        let game = match Rc::try_unwrap(owner) {
            Ok(game) => game.into_inner(),
            Err(owner) => {
                self.local = Some(owner);
                return false;
            }
        };
        match worker.try_step(Box::new(game)) {
            Ok(()) => true,
            Err(SubmitError::Full(game) | SubmitError::Closed(game)) => {
                self.local = Some(Rc::new(RefCell::new(*game)));
                self.disabled = true;
                false
            }
        }
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn start(&mut self) -> bool {
        false
    }

    /// Animation samples never wait. An input or a subsequent fixed tick
    /// joins the preceding step before reading or changing the world.
    pub(super) fn collect(&mut self, wait: bool) -> io::Result<bool> {
        if self.local.is_some() {
            return Ok(false);
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(worker) = self.worker.as_mut() {
            let next = if wait {
                Some(worker.receive().map_err(io::Error::other)?)
            } else {
                worker.poll().map_err(io::Error::other)?
            };
            if let Some(game) = next {
                self.local = Some(Rc::new(RefCell::new(*game)));
                return Ok(true);
            }
            return Ok(false);
        }
        Err(io::Error::other("Ironwood simulation stopped"))
    }
}

// Fixed playback has a known next input. Transfer the complete session
// after publication so its next tick overlaps rendering. Network sessions
// are polled only on real clock ticks and consumed as soon as ready.
use super::{BattleSample, room::endurance::Source};
type Outcome = io::Result<(bool, Option<BattleSample>)>;

fn advance<S: Source>(state: &mut S, measure: bool) -> Outcome {
    let mut row = measure.then(BattleSample::default);
    let start = measure.then(std::time::Instant::now);
    let changed = state.advance(row.as_mut())?;
    if let Some((row, at)) = row.as_mut().zip(start) {
        row.simulation_ns = at.elapsed().as_nanos();
    }
    Ok((changed, row))
}

#[cfg(not(target_family = "wasm"))]
type ClockWorker<S> = SimulationThread<Box<S>, (Box<S>, Outcome)>;

pub(super) struct Clock<S> {
    session: Option<Box<S>>,
    measure: bool,
    step: fn(&mut S, bool) -> Outcome,
    #[cfg(not(target_family = "wasm"))]
    worker: Option<ClockWorker<S>>,
}

impl<S: Send + 'static> Clock<S> {
    pub(super) fn new(session: S, measure: bool) -> Self
    where
        S: Source,
    {
        Self::with_step(session, measure, advance::<S>)
    }

    fn with_step(session: S, measure: bool, step: fn(&mut S, bool) -> Outcome) -> Self {
        Self {
            session: Some(Box::new(session)),
            step,
            measure,
            #[cfg(not(target_family = "wasm"))]
            worker: None,
        }
    }
    pub(super) fn pending(&self) -> bool {
        self.session.is_none()
    }
    pub(super) fn session(&self) -> io::Result<&S> {
        self.session
            .as_deref()
            .ok_or_else(|| io::Error::other("simulation has no completed snapshot"))
    }
    fn session_mut(&mut self) -> io::Result<&mut S> {
        self.session
            .as_deref_mut()
            .ok_or_else(|| io::Error::other("simulation has no completed snapshot"))
    }

    pub(super) fn submit(&mut self) -> io::Result<()> {
        #[cfg(not(target_family = "wasm"))]
        {
            let measure = self.measure;
            let step = self.step;
            if self.worker.is_none() {
                self.worker = Some(SimulationThread::spawn(
                    std::num::NonZeroUsize::MIN,
                    move || {
                        Ok(move |mut session: Box<S>| {
                            let result = step(&mut *session, measure);
                            (session, result)
                        })
                    },
                )?);
            }
            let worker = self
                .worker
                .as_mut()
                .ok_or_else(|| io::Error::other("simulation unavailable"))?;
            let next = self
                .session
                .take()
                .ok_or_else(|| io::Error::other("duplicate simulation dispatch"))?;
            if let Err(SubmitError::Closed(s) | SubmitError::Full(s)) = worker.try_step(next) {
                self.session = Some(s);
                return Err(io::Error::other("simulation queue stopped"));
            }
        }
        Ok(())
    }
    pub(super) fn finish(&mut self, wait: bool) -> Outcome {
        if let Some(s) = self.session.as_mut() {
            return (self.step)(&mut **s, self.measure);
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(worker) = &mut self.worker {
            let (session, result) = if wait {
                worker.receive().map_err(io::Error::other)?
            } else if let Some(ready) = worker.poll().map_err(io::Error::other)? {
                ready
            } else {
                return Ok((false, None));
            };
            self.session = Some(session);
            return result;
        }
        Err(io::Error::other("no simulation thread"))
    }
}

use super::{Event, Ironwood, Landscape, Pos, PublishedFigures, SceneScope, Station, duel, room};

/// Socket workers retain ownership of transport. The simulation worker
/// applies only complete protocol updates, never a partial network packet.
pub(super) enum Link {
    Room(Box<room::Room>, Station),
    Duel(Box<(duel::Duel, duel::Worker)>),
}
impl Link {
    fn advance(&mut self) -> io::Result<bool> {
        match self {
            Self::Room(s, _) => s.poll(),
            Self::Duel(pair) => pair.1.advance(&mut pair.0, None),
        }
    }
    fn present(
        &mut self,
        ui: &mut Ironwood,
        landscape: &mut Landscape,
        rows: &mut PublishedFigures,
        phase: Option<f64>,
    ) {
        rows.ready_phase = phase;
        let draw = |b: &Battle| {
            landscape.update(b, ui);
            b.draw_updates(ui, Some(rows));
        };
        match self {
            Self::Room(s, _) => s.view(draw),
            Self::Duel(pair) => pair.0.view(draw),
        }
        rows.ready_phase = None;
    }
    fn status(&self, ui: &mut Ironwood) {
        if let Self::Room(s, _) = self {
            ui.set_seat(s.label());
            if let Some(note) = s.notice() {
                ui.set_hint(note.into());
            }
        }
    }
}

enum NetworkTurn<'a> {
    Tick,
    Sample(f64),
    Input(&'a str, Pos, Pos),
}

struct Connection {
    clock: Clock<Link>,
    landscape: Landscape,
    rows: PublishedFigures,
    phase: f64,
}
impl Connection {
    fn apply(&mut self, ui: &mut Ironwood, turn: NetworkTurn<'_>) -> io::Result<()> {
        let tick = matches!(turn, NetworkTurn::Tick);
        let animate = ui.get_smooth_motion();
        let threaded = cfg!(not(target_family = "wasm")) && ui.get_threaded_simulation() && animate;
        if let NetworkTurn::Sample(alpha) = turn {
            self.phase = alpha;
        }
        let was_pending = self.clock.pending();
        if was_pending || (tick && !threaded) {
            let (changed, _) = self.clock.finish(!matches!(turn, NetworkTurn::Sample(_)))?;
            if !self.clock.pending() {
                let session = self.clock.session_mut()?;
                if changed {
                    session.present(
                        ui,
                        &mut self.landscape,
                        &mut self.rows,
                        was_pending.then_some(if tick { 1. } else { self.phase }),
                    );
                    if was_pending {
                        ui.invoke_play_cue();
                    }
                }
                if was_pending {
                    ui.set_step_pending(false);
                }
                session.status(ui);
            }
        }
        match turn {
            NetworkTurn::Tick if threaded => {
                self.phase = xrack_runtime::current_step_interpolation().unwrap_or(0.);
                self.clock.submit()?;
                ui.set_step_pending(true);
                xrack_runtime::coalesce_frame_presentation();
            }
            NetworkTurn::Tick => {}
            NetworkTurn::Sample(alpha) => {
                let t = if self.clock.pending() { 1. } else { alpha };
                if self.rows.sample_phase != t {
                    self.rows.sample(ui, t);
                }
            }
            NetworkTurn::Input(code, a, p) => {
                let session = self.clock.session_mut()?;
                match session {
                    Link::Room(s, Station::Watch) => {
                        if code.eq_ignore_ascii_case("f6") {
                            s.cycle();
                            // Different seats can observe entirely different
                            // entities at the same tick. Never blend seats.
                            self.rows = PublishedFigures::default();
                            self.landscape = Landscape::default();
                            session.present(ui, &mut self.landscape, &mut self.rows, None);
                            session.status(ui);
                        }
                    }
                    Link::Room(s, _) => {
                        if let Some(event) = Event::input(code, a, p) {
                            if s.input(event) {
                                session.present(ui, &mut self.landscape, &mut self.rows, None);
                            } else {
                                ui.set_hint(
                                    "Order unavailable in this room, or input queue full".into(),
                                );
                            }
                        }
                    }
                    Link::Duel(pair) => {
                        if let Some(event) = Event::input(code, a, p)
                            && !pair.1.enqueue(event)
                        {
                            ui.set_hint("Order unsupported online or input buffer full".into());
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

pub(super) fn network(uhd: bool, mut session: Link) -> io::Result<(Ironwood, SceneScope)> {
    let mut ui = Ironwood::new();
    let mut scope = SceneScope::new();
    ui.set_uhd(uhd);
    let mut landscape = Landscape::default();
    let mut rows = PublishedFigures::default();
    session.present(&mut ui, &mut landscape, &mut rows, None);
    session.status(&mut ui);
    let mut connection = Connection {
        clock: Clock::with_step(session, false, |s, _| {
            s.advance().map(|changed| (changed, None))
        }),
        landscape,
        rows,
        phase: 0.,
    };
    let mut stopped = false;
    let update = Rc::new(RefCell::new(
        move |ui: &mut Ironwood, turn: NetworkTurn<'_>| {
            if !stopped && let Err(e) = connection.apply(ui, turn) {
                stopped = true;
                ui.set_step_pending(false);
                ui.set_playing(false);
                ui.set_hint(format!("Multiplayer stopped · {e}"));
            }
        },
    ));
    let input = update.clone();
    scope.keep(
        ui.issue()
            .connect_component(ui.as_weak(), move |ui, (code, x, y, tx, ty)| {
                input.borrow_mut()(ui, NetworkTurn::Input(code, Pos(*x, *y), Pos(*tx, *ty)));
            }),
    );
    let sample = update.clone();
    scope.keep(
        ui.sample_motion()
            .connect_component(ui.as_weak(), move |ui, t| {
                sample.borrow_mut()(ui, NetworkTurn::Sample(super::display_fraction(*t)));
            }),
    );
    scope.keep(ui.frame().connect_component(ui.as_weak(), move |ui, ()| {
        update.borrow_mut()(ui, NetworkTurn::Tick)
    }));
    ui.set_playing(true);
    Ok((ui, scope))
}
