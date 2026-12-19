//! A synchronous network seat for a separate Studio child process. The
//! editor submits a turn to both children before waiting for either reply.
use crate::{
    Arena, Ironwood, Landscape,
    battle::Pos,
    duel::{self, Duel, Socket},
    link::Event,
    maps::Scenario,
};
use std::{
    cell::RefCell,
    io,
    net::{Ipv4Addr, SocketAddr, TcpListener},
    rc::Rc,
    time::{Duration, Instant},
};
use xrack_game::map::WorldMap;
use xrack_runtime::SceneScope;

pub struct DebugSeat {
    duel: Duel,
    socket: Socket,
    origins: crate::bindings::Origins,
    rows: crate::PublishedFigures,
    landscape: Landscape,
    inputs: Rc<RefCell<Vec<Event>>>,
}
impl DebugSeat {
    pub fn accept(
        listener: TcpListener,
        map: WorldMap,
    ) -> io::Result<(Self, Ironwood, SceneScope)> {
        let until = Instant::now() + Duration::from_secs(10);
        listener.set_nonblocking(true)?;
        let stream = loop {
            match listener.accept() {
                Ok((stream, addr)) if addr.ip().is_loopback() => break stream,
                Ok(_) => return Err(io::Error::other("Only local seats are supported")),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(err) => return Err(err),
            }
        };
        stream.set_nonblocking(false)?;
        let (duel, socket) = Socket::serve_stream(
            stream,
            1,
            Arena::Custom,
            Some(Scenario::new(map)?),
            Default::default(),
        )?;
        Ok(Self::mount(duel, socket))
    }
    pub fn join(port: u16) -> io::Result<(Self, Ironwood, SceneScope)> {
        let (duel, socket) = Socket::join(
            SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            Default::default(),
        )?;
        Ok(Self::mount(duel, socket))
    }
    fn mount(mut duel: Duel, socket: Socket) -> (Self, Ironwood, SceneScope) {
        let origins = duel
            .game
            .scenario
            .as_ref()
            .map(|s| crate::authoring_origins(&duel.game, s.map()))
            .unwrap_or_default();
        let mut ui = Ironwood::new();
        let mut scope = SceneScope::new();
        let mut landscape = Landscape::default();
        duel.view(|g| {
            landscape.update(g, &mut ui);
            g.draw(&mut ui);
        });
        let inputs = Rc::new(RefCell::new(Vec::new()));
        let inbox = inputs.clone();
        scope.keep(
            ui.issue()
                .connect_component(ui.as_weak(), move |ui, (code, x, y, tx, ty)| {
                    if let Some(event) = Event::input(code, Pos(*x, *y), Pos(*tx, *ty)) {
                        let mut events = inbox.borrow_mut();
                        if event.duel_input() && events.len() < duel::LIMIT {
                            events.push(event);
                        } else {
                            ui.set_hint("Unavailable online or command buffer full".into());
                        }
                    }
                }),
        );
        ui.set_playing(false);
        ui.set_hosted(true);
        ui.set_profiling_allowed(false);
        (
            Self {
                duel,
                socket,
                landscape,
                origins,
                rows: Default::default(),
                inputs,
            },
            ui,
            scope,
        )
    }
    pub fn tick(&self) -> u64 {
        self.duel.game.tick.into()
    }
    pub fn sample(&self) -> (u64, u64) {
        (self.duel.game.tick.into(), self.duel.digest())
    }
    pub fn health(&self) -> std::collections::BTreeMap<u32, i64> {
        crate::bindings::health(&self.duel.game, &self.origins)
    }
    pub fn apply_poses(&mut self, poses: &crate::bindings::Poses) {
        crate::bindings::apply(&mut self.duel.game, &self.origins, &mut self.rows, poses);
    }
    pub fn turn(&mut self) -> io::Result<()> {
        let inputs = std::mem::take(&mut *self.inputs.borrow_mut());
        self.socket.step(&mut self.duel, inputs, None)
    }
    pub fn advance(&mut self, game: &mut Ironwood, steps: u32) -> io::Result<()> {
        for _ in 0..steps {
            self.turn()?;
        }
        self.duel.view(|g| {
            self.landscape.update(g, game);
            g.draw_updates(game, Some(&mut self.rows));
        });
        Ok(())
    }
}
