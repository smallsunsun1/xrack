//! Two isolated game processes own the simulations and their loopback link.
//! Publish a viewport pair only after both sequence numbers and digests agree.
use super::{
    Client, ConnectedPlayer, Document, Input, Lease, Presenter, Reply, Request, Transport, invalid,
    wire,
};
use std::{
    cell::RefCell,
    io,
    path::Path,
    rc::Rc,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use connected_ui::{PeerMetric, PeerSample, PeerStats};
struct Packet {
    simulation: Option<(u64, u64)>,
    update_us: u64,
    render_us: u64,
    metrics: Vec<(String, String)>,
    body: Vec<u8>,
    tick: u64,
    digest: u64,
    summary: String,
}
struct Turn {
    seq: u64,
    steps: u32,
    inputs: [usize; 2],
    leases: [Arc<Lease>; 2],
    replies: [Option<Packet>; 2],
}
pub(super) struct Players {
    clients: [Client; 2],
    serial: u64,
    raster: wire::FrameSize,
    history: [std::collections::VecDeque<f64>; 2],
    pending: Option<Turn>,
    events: [Vec<Input>; 2],
    pub tick: u64,
    pub digest: u64,
    first: bool,
}
fn receive(client: &mut Client) -> io::Result<Reply> {
    match client.poll(true)? {
        Some((reply, body)) if body.is_empty() => Ok(reply),
        _ => Err(invalid("Unexpected network handshake payload")),
    }
}
fn start(doc: &Document, exe: &Path, transport: Transport) -> io::Result<(Client, u64)> {
    let (client, reply) = Client::connect(doc, exe, transport)?;
    let Reply::Opened { view } = reply else {
        return Err(invalid("Missing seat scene"));
    };
    if !client.session.pair {
        return Err(invalid("Player does not support a network seat"));
    }
    Ok((client, view.world))
}
impl Players {
    pub fn connect(doc: &Document, exe: &Path, transport: Transport) -> io::Result<Self> {
        let (mut west, world) = start(doc, exe, transport)?;
        let (mut east, other) = start(doc, exe, transport)?;
        if west.session.metal != east.session.metal {
            return Err(invalid("Different peer transports"));
        }
        west.submit(Request::Listen { world })?;
        let Reply::Listening { port } = receive(&mut west)? else {
            return Err(invalid("No local listener"));
        };
        west.submit(Request::Accept)?;
        east.submit(Request::Join { world: other, port })?;
        let Reply::Joined {
            east: false,
            tick,
            digest,
        } = receive(&mut west)?
        else {
            return Err(invalid("Wrong west seat"));
        };
        let Reply::Joined {
            east: true,
            tick: at,
            digest: other,
        } = receive(&mut east)?
        else {
            return Err(invalid("Wrong east seat"));
        };
        if tick != at || digest != other {
            return Err(invalid("Seats started in different states"));
        }
        Ok(Self {
            clients: [west, east],
            serial: 0,
            raster: Default::default(),
            history: Default::default(),
            pending: None,
            events: Default::default(),
            tick,
            digest,
            first: true,
        })
    }
    pub fn set_density(&mut self, scale: f64) {
        let raster = if self.clients.iter().all(|c| c.session.native_frames) {
            wire::FrameSize::for_scale(scale)
        } else {
            wire::FrameSize::default()
        };
        if self.raster != raster {
            self.raster = raster;
            self.first = true;
        }
    }
    pub fn submit(&mut self, steps: u32, display: &Screens) -> io::Result<bool> {
        if self.pending.is_some() {
            return Err(invalid("Turn already in progress"));
        }
        for presenter in display {
            let mut surface = presenter.borrow_mut();
            surface.poll();
            if let Some(error) = surface.problem.take() {
                return Err(invalid(error));
            }
        }
        let (Some(a), Some(b)) = (
            self.clients[0].frames.acquire_at(self.raster),
            self.clients[1].frames.acquire_at(self.raster),
        ) else {
            return Ok(false);
        };
        self.serial += 1;
        let leases = [a, b];
        let inputs = self.events.each_ref().map(Vec::len);
        for (i, client) in self.clients.iter_mut().enumerate() {
            client.submit(Request::PeerStep {
                raster: self.raster,
                seq: self.serial,
                slot: leases[i].index,
                steps,
                events: std::mem::take(&mut self.events[i]),
            })?;
        }
        self.pending = Some(Turn {
            steps,
            inputs,
            seq: self.serial,
            leases,
            replies: [None, None],
        });
        Ok(true)
    }
    pub fn receive(
        &mut self,
        ui: &mut ConnectedPlayer,
        display: &Screens,
        wait: bool,
    ) -> io::Result<bool> {
        let Some(turn) = &mut self.pending else {
            return Ok(true);
        };
        for (i, client) in self.clients.iter_mut().enumerate() {
            if turn.replies[i].is_some() {
                continue;
            }
            let Some((reply, body)) = client.poll(wait)? else {
                continue;
            };
            let Reply::PeerFrame {
                simulation,
                seq,
                slot,
                tick,
                digest,
                visible,
                selected,
                metrics,
                update_us,
                render_us,
            } = reply
            else {
                return Err(invalid("Unexpected peer frame"));
            };
            if seq != turn.seq || slot != turn.leases[i].index || tick < self.tick {
                return Err(invalid("Expired peer frame"));
            }
            super::validate_frame(client.session.metal, turn.leases[i].raster, &body)?;
            turn.replies[i] = Some(Packet {
                simulation,
                body,
                tick,
                digest,
                summary: format!("{selected}    ·    {visible}"),
                metrics,
                update_us,
                render_us,
            });
        }
        let [Some(a), Some(b)] = &turn.replies else {
            return Ok(false);
        };
        if a.simulation != b.simulation {
            return Err(invalid(format!(
                "Authored simulation divergence at {} · {:?} / {:?}",
                a.tick, a.simulation, b.simulation
            )));
        }
        let simulation = a
            .simulation
            .map(|(tick, _)| format!("    ·    ECS #{tick}"))
            .unwrap_or_default();
        if a.tick != b.tick || a.digest != b.digest {
            return Err(invalid(format!(
                "Divergence at {} / {} · {:016x} / {:016x}",
                a.tick, b.tick, a.digest, b.digest
            )));
        }
        for (i, packet) in [a, b].into_iter().enumerate() {
            let history = &mut self.history[i];
            if history.len() >= 60 {
                history.pop_front();
            }
            history.push_back(packet.update_us.saturating_add(packet.render_us) as f64 / 1000.);
            let samples = history
                .iter()
                .enumerate()
                .map(|(index, &elapsed)| PeerSample {
                    slot: (60 - history.len() + index) as i64,
                    elapsed,
                })
                .collect::<Vec<_>>()
                .into();
            let metrics = packet
                .metrics
                .iter()
                .take(4)
                .enumerate()
                .map(|(slot, (label, value))| PeerMetric {
                    slot: slot as i64,
                    label: label.clone(),
                    value: value.clone(),
                })
                .collect::<Vec<_>>()
                .into();
            let stats = PeerStats {
                metrics,
                samples,
                update_ms: format!("{:.2}", packet.update_us as f64 / 1000.),
                render_ms: format!("{:.2}", packet.render_us as f64 / 1000.),
                steps: turn.steps.into(),
                inputs: turn.inputs[i] as i64,
            };
            if i == 0 {
                ui.set_west_stats(stats);
            } else {
                ui.set_east_stats(stats);
            }
        }
        self.tick = a.tick;
        self.digest = a.digest;
        ui.set_west_name(a.summary.clone());
        ui.set_east_name(b.summary.clone());
        let metal = self.clients[0].session.metal;
        ui.set_pair_shared(metal);
        for (i, client) in self.clients.iter().enumerate() {
            if metal {
                display[i]
                    .borrow_mut()
                    .show(&client.frames, turn.leases[i].clone());
            } else if let Some(packet) = turn.replies[i].take() {
                let image = super::png(packet.body, turn.leases[i].raster);
                if i == 0 {
                    ui.set_west_frame(image);
                } else {
                    ui.set_east_frame(image);
                }
            }
        }
        ui.set_pair_ready(true);
        ui.set_pair_revision(ui.get_pair_revision().wrapping_add(1));
        ui.set_pair_status(format!(
            "TCP   ·   {}    /    {}     ·     #{:06}    ·    {:016x}{simulation}",
            self.clients[0].session.transport(),
            self.clients[1].session.transport(),
            self.tick,
            self.digest
        ));
        self.pending = None;
        self.first = false;
        Ok(true)
    }
    pub fn input(&mut self, east: bool, event: Input) {
        let events = &mut self.events[usize::from(east)];
        if !event.valid() {
            return;
        }
        if matches!(event, Input::Pointer { phase: 1, .. })
            && matches!(events.last(), Some(Input::Pointer { phase: 1, .. }))
        {
            events.pop();
        }
        if events.len() < wire::MAX_EVENTS {
            events.push(event);
        }
    }
    #[cfg(test)]
    pub fn kill_east(&mut self) {
        self.clients[1].terminate_for_test();
    }
}
type Screens = [Rc<RefCell<Presenter>>; 2];
#[derive(Default)]
pub(super) struct Pair {
    starting: Option<mpsc::Receiver<io::Result<Players>>>,
    pub players: Option<Players>,
    pub screens: Screens,
    deadline: Option<Instant>,
    steps: u32,
}
impl Pair {
    pub fn start(
        &mut self,
        ui: &mut ConnectedPlayer,
        doc: Document,
        exe: std::path::PathBuf,
        transport: Transport,
    ) -> io::Result<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("studio-local-duel".into())
            .spawn(move || {
                let _ = tx.send(Players::connect(&doc, &exe, transport));
            })?;
        self.starting = Some(rx);
        ui.set_pair_status(String::new());
        ui.set_pair_revision(0);
        ui.set_pair_ready(false);
        ui.set_pair_open(true);
        ui.set_failed(false);
        ui.set_paused(true);
        Ok(())
    }
    pub fn stop(&mut self, ui: &mut ConnectedPlayer) {
        self.players = None;
        self.starting = None;
        self.steps = 0;
        self.deadline = None;
        ui.set_pair_ready(false);
        ui.set_pair_open(false);
        ui.set_paused(true);
        ui.set_failed(false);
        ui.set_west_frame(Default::default());
        ui.set_east_frame(Default::default());
        for surface in &self.screens {
            *surface.borrow_mut() = Presenter::default();
        }
    }
    pub fn input(&mut self, east: bool, event: Input) {
        if let Some(players) = &mut self.players {
            players.input(east, event);
        }
    }
    pub fn command(&mut self, ui: &mut ConnectedPlayer, cmd: &str) {
        match cmd {
            "pair-stop" => self.stop(ui),
            "pair-pause" => {
                ui.set_paused(!ui.get_paused());
                self.steps = 0;
                self.deadline = Some(Instant::now());
            }
            "pair-step" => {
                ui.set_paused(true);
                self.steps = (self.steps + 1).min(4);
            }
            _ => {}
        }
    }
    pub fn pump(&mut self, ui: &mut ConnectedPlayer) {
        if let Err(e) = self.advance(ui) {
            self.players = None;
            self.starting = None;
            ui.set_failed(true);
            ui.set_paused(true);
            ui.set_pair_ready(false);
            ui.set_pair_status(e.to_string());
        }
    }
    fn advance(&mut self, ui: &mut ConnectedPlayer) -> io::Result<()> {
        if let Some(rx) = &self.starting {
            match rx.try_recv() {
                Ok(result) => {
                    self.players = Some(result?);
                    self.starting = None;
                    self.deadline = Some(Instant::now());
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                Err(_) => return Err(invalid("Pair startup interrupted")),
            }
        }
        let Some(players) = &mut self.players else {
            return Ok(());
        };
        if players.clients.iter_mut().any(|c| c.exited()) {
            return Err(invalid("One player exited. Stop to return to the draft."));
        }
        if !players.receive(ui, &self.screens, false)? {
            return Ok(());
        }
        let now = Instant::now();
        let at = self.deadline.unwrap_or(now);
        let elapsed = now.saturating_duration_since(at);
        let steps = if ui.get_paused() {
            self.steps.min(1)
        } else {
            (elapsed.as_millis() / 50).min(4) as u32
        };
        players.set_density(ui.get_seat_scale());
        if (players.first || steps > 0) && players.submit(steps, &self.screens)? {
            self.steps = self.steps.saturating_sub(steps);
            self.deadline = Some(if elapsed > Duration::from_millis(250) || ui.get_paused() {
                now
            } else {
                at + Duration::from_millis(u64::from(steps) * 50)
            });
        }
        Ok(())
    }
}
