//! In-editor local multiplayer. Every participant owns a full session.
//! Connected loopback sockets carry requests and the last 64 authoritative
//! input frames. Late clients replay missing fixed steps, never the host world.
pub(crate) mod remote;
use super::{Editor, Studio, invalid, play::Session};
use crate::GameProfile;
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, io, net::UdpSocket};
use xrack_game::map::WorldMap;

#[derive(Clone, Copy, Serialize, Deserialize)]
enum Request {
    Move([i16; 2]),
    Cast,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Input {
    actor: Option<u32>,
    command: Request,
}
impl Input {
    fn apply(self, s: &mut Session, map: &WorldMap) -> io::Result<()> {
        match self.command {
            Request::Move(point) => s.direct_actor(map, None, point.map(f64::from), self.actor),
            Request::Cast => s.cast_actor(self.actor),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
struct Frame {
    step: u64,
    action: Option<Input>,
    // Compare the same actor at the same simulation step, even under lag.
    actor: u32,
    pos: Option<[f64; 3]>,
}
struct Transmission {
    input: Input,
    due: u64,
    attempts: u32,
}
#[derive(Clone, Copy)]
struct Network {
    lag: u64,
    loss: u32,
    uplink: u32,
    jitter: u32,
    delay: u64,
}
impl Network {
    fn read(ui: &Studio) -> Self {
        Self {
            lag: ui.get_lab_lag().clamp(0, 24) as u64,
            loss: ui.get_lab_loss().clamp(0, 80) as u32,
            uplink: ui.get_lab_uplink_loss().clamp(0, 80) as u32,
            jitter: ui.get_lab_jitter().clamp(0, 10) as u32,
            delay: ui.get_lab_input_lag().clamp(0, 24) as u64,
        }
    }
}
struct Client {
    session: Session,
    up: UdpSocket,
    down: UdpSocket,
    queue: VecDeque<(u64, Vec<u8>)>,
    step: u64,
    delivered: u64,
    dropped: u64,
    online: bool,
    // Only one outstanding upstream packet per client. Sequence numbers
    // suppress late duplicate datagrams after a retry.
    pending: Option<Transmission>,
    serial: u64,
    retries: u64,
    uplink_lost: u64,
    rejoins: u64,
    outstanding: u64,
    bytes: u64,
    drift: f64,
    recovered: u64,
    seed: u32,
}
impl Client {
    fn new(map: &WorldMap, registry: &GameProfile, seed: u32) -> io::Result<Self> {
        Self::connected(registry.start(map, Default::default())?, seed, 0)
    }
    fn connected(session: Session, seed: u32, step: u64) -> io::Result<Self> {
        let socket = || -> io::Result<UdpSocket> {
            let s = UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
            s.set_nonblocking(true)?;
            Ok(s)
        };
        let up = socket()?;
        let down = socket()?;
        up.connect(down.local_addr()?)?;
        down.connect(up.local_addr()?)?;
        Ok(Self {
            up,
            down,
            session,
            seed,
            step,
            delivered: 0,
            dropped: 0,
            bytes: 0,
            drift: 0.,
            recovered: 0,
            queue: VecDeque::new(),
            pending: None,
            online: true,
            serial: 0,
            retries: 0,
            uplink_lost: 0,
            rejoins: 0,
            outstanding: 0,
        })
    }
    fn rand(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        self.seed
    }
    fn input(&mut self, input: Input, frame: u64, net: Network) -> io::Result<()> {
        if !self.online {
            return Err(invalid("Client disconnected"));
        }
        if self.pending.is_some() {
            return Err(invalid("Previous command awaits host confirmation"));
        }
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some(Transmission {
            input,
            due: frame + net.delay + 1,
            attempts: 0,
        });
        Ok(())
    }
    fn request(&mut self, frame: u64, net: Network) -> io::Result<Option<Input>> {
        if !self.online || self.pending.is_none() {
            return Ok(None);
        }
        if let Some(mut sent) = self.pending.take() {
            if sent.due <= frame {
                if sent.attempts > 0 {
                    self.retries += 1;
                }
                sent.attempts += 1;
                if self.rand() % 100 < net.uplink {
                    self.uplink_lost += 1;
                } else {
                    self.bytes += self
                        .up
                        .send(&serde_json::to_vec(&(self.serial, sent.input))?)?
                        as u64;
                }
                sent.due = frame + 3;
            }
            self.pending = Some(sent);
        }
        let mut buf = [0; 256];
        loop {
            match self.down.recv(&mut buf) {
                Ok(n) => {
                    let (serial, input): (u64, Input) = serde_json::from_slice(&buf[..n])?;
                    if serial != self.serial {
                        continue;
                    }
                    self.pending = None;
                    return Ok(Some(input));
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) => return Err(e),
            }
        }
    }
    fn deliver(
        &mut self,
        frame: u64,
        net: Network,
        bytes: &[u8],
        map: &WorldMap,
    ) -> io::Result<()> {
        if !self.online {
            return Ok(());
        }
        if self.rand() % 100 < net.loss {
            self.dropped += 1;
        } else {
            let due = frame + net.lag + u64::from(self.rand() % (net.jitter + 1));
            // A decrease in artificial lag must not stall behind older packets.
            let at = self.queue.partition_point(|(t, _)| *t <= due);
            self.queue.insert(at, (due, bytes.to_vec()));
        }
        while self.queue.front().is_some_and(|(due, _)| *due <= frame) {
            if let Some((_, packet)) = self.queue.pop_front() {
                self.bytes += self.down.send(&packet)? as u64;
                self.outstanding += 1;
            }
        }
        self.receive(map)
    }
    fn receive(&mut self, map: &WorldMap) -> io::Result<()> {
        if !self.online {
            return Ok(());
        }
        let mut buf = [0; 16384];
        loop {
            let n = match self.up.recv(&mut buf) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            };
            let records: Vec<Frame> = serde_json::from_slice(&buf[..n])?;
            self.delivered += 1;
            self.outstanding = self.outstanding.saturating_sub(1);
            let mut count = 0u64;
            for f in records {
                if f.step <= self.step {
                    continue;
                }
                if f.step != self.step + 1 {
                    return Err(invalid(
                        "Client lag exceeds 64 steps, Restart multiplayer preview",
                    ));
                }
                if let Some(cmd) = f.action {
                    cmd.apply(&mut self.session, map)?;
                }
                self.session.step().map_err(io::Error::other)?;
                self.step = f.step;
                self.drift = match (self.session.position(f.actor), f.pos) {
                    (Some(a), Some(b)) => (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt(),
                    (None, None) => 0.,
                    _ => return Err(invalid("Authoritative object missing on client")),
                };
                count += 1;
            }
            self.recovered += count.saturating_sub(1);
        }
        Ok(())
    }
}
struct Sample {
    frame: u64,
    client: usize,
    step: u64,
    online: bool,
    controlled: Option<u32>,
    config: Network,
    received: u64,
    dropped: u64,
    lost: u64,
    retries: u64,
    rejoins: u64,
    bytes: u64,
    drift: f64,
}
pub(super) struct Lab {
    samples: VecDeque<Sample>,
    host: Session,
    clients: Vec<Client>,
    map: WorldMap,
    frame: u64,
    polls: u8,
    history: VecDeque<Frame>,
    pending: Option<Input>,
    controllers: Vec<Option<u32>>,
    next_input: usize,
    pub selected: usize,
    actor: u32,
    series: VecDeque<crate::studio_ui::NetworkBar>,
}
impl Lab {
    fn new(map: &WorldMap, reg: &GameProfile, num: usize, focus: Option<u32>) -> io::Result<Self> {
        let actor = focus
            .or_else(|| map.objects.first().map(|o| o.id))
            .ok_or_else(|| invalid("Empty scene"))?;
        Ok(Self {
            host: reg.start(map, Default::default())?,
            clients: (0..num)
                .map(|i| Client::new(map, reg, i as u32 + 123))
                .collect::<io::Result<_>>()?,
            map: map.clone(),
            frame: 0,
            polls: 0,
            history: VecDeque::new(),
            pending: None,
            controllers: vec![None; num + 1],
            next_input: 0,
            selected: 0,
            actor,
            series: VecDeque::new(),
            samples: VecDeque::new(),
        })
    }
    fn reconnect(&mut self, index: usize) -> io::Result<()> {
        let c = self
            .clients
            .get_mut(index)
            .ok_or_else(|| invalid("Select a client"))?;
        let replica = self.host.fork(&self.map)?;
        let mut new = Client::connected(replica, c.seed, self.frame)?;
        new.rejoins = c.rejoins + 1;
        new.retries = c.retries;
        new.dropped = c.dropped;
        new.uplink_lost = c.uplink_lost;
        new.delivered = c.delivered;
        new.bytes = c.bytes;
        new.recovered = c.recovered;
        *c = new;
        Ok(())
    }
    fn step(&mut self, net: Network) -> io::Result<()> {
        let mut action = None;
        for _ in 0..self.controllers.len() {
            let i = self.next_input;
            self.next_input = (i + 1) % self.controllers.len();
            action = if i == 0 {
                self.pending.take()
            } else {
                self.clients[i - 1].request(self.frame + 1, net)?
            };
            if let Some(input) = action {
                if self.controllers[i] != input.actor {
                    return Err(invalid("Command does not match controlled object"));
                }
                break;
            }
        }
        if let Some(cmd) = action {
            cmd.apply(&mut self.host, &self.map)?;
        }
        self.host.step().map_err(io::Error::other)?;
        self.frame += 1;
        self.polls = 0;
        self.history.push_back(Frame {
            step: self.frame,
            action,
            actor: self.actor,
            pos: self.host.position(self.actor),
        });
        if self.history.len() > 64 {
            self.history.pop_front();
        }
        let payload = serde_json::to_vec(&self.history)?;
        if payload.len() > 16384 {
            return Err(invalid("Sync record exceeds UDP Package limit"));
        }
        let mut worst = 0;
        let mut lost = false;
        for i in 0..self.clients.len() {
            if !self.clients[i].online {
                continue;
            }
            if self.frame - self.clients[i].step > 64 {
                self.reconnect(i)?;
                continue;
            }
            let client = &mut self.clients[i];
            let n = client.dropped;
            client.deliver(self.frame, net, &payload, &self.map)?;
            worst = worst.max(self.frame - client.step);
            lost |= client.dropped > n;
        }
        for (index, c) in self.clients.iter().enumerate() {
            if self.samples.len() == 4096 {
                self.samples.pop_front();
            }
            self.samples.push_back(Sample {
                frame: self.frame,
                client: index + 1,
                step: c.step,
                online: c.online,
                controlled: self.controllers[index + 1],
                config: net,
                received: c.delivered,
                dropped: c.dropped,
                lost: c.uplink_lost,
                retries: c.retries,
                rejoins: c.rejoins,
                bytes: c.bytes,
                drift: c.drift,
            });
        }
        self.series.push_back(crate::studio_ui::NetworkBar {
            age: worst as i64,
            lost,
        });
        if self.series.len() > 96 {
            self.series.pop_front();
        }
        Ok(())
    }
    fn export(&self, source: &std::path::Path) -> io::Result<String> {
        use std::io::Write;
        if self.samples.is_empty() {
            return Err(invalid("Advance simulation first"));
        }
        let parent = source
            .parent()
            .ok_or_else(|| invalid("Cannot find scene folder"))?;
        let mut file = tempfile::Builder::new()
            .prefix("xrack-network-")
            .suffix(".csv")
            .tempfile_in(parent)?;
        writeln!(
            file,
            "host_step,client,client_step,online,controlled_id,uplink_delay_steps,uplink_loss_percent,downlink_delay_steps,downlink_loss_percent,jitter_steps,received,downlink_dropped,uplink_dropped,retries,snapshot_restores,bytes,position_error"
        )?;
        for s in &self.samples {
            let n = s.config;
            writeln!(
                file,
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                s.frame,
                s.client,
                s.step,
                s.online,
                s.controlled.map(|id| id.to_string()).unwrap_or_default(),
                n.delay,
                n.uplink,
                n.lag,
                n.loss,
                n.jitter,
                s.received,
                s.dropped,
                s.lost,
                s.retries,
                s.rejoins,
                s.bytes,
                if s.online {
                    s.drift.to_string()
                } else {
                    String::new()
                }
            )?;
        }
        file.as_file().sync_all()?;
        let (_, path) = file.keep().map_err(|e| e.error)?;
        Ok(path.to_string_lossy().into_owned())
    }
    fn show(&self, ui: &mut Studio) {
        let mut endpoints = vec![crate::studio_ui::Entry {
            slot: 0,
            key: 0,
            label: format!("Host    ·    F{}", self.frame),
            chosen: self.selected == 0,
        }];
        for (i, c) in self.clients.iter().enumerate() {
            endpoints.push(crate::studio_ui::Entry {
                slot: (i + 1) as i64,
                key: (i + 1) as i64,
                label: if !c.online {
                    format!("Client {}   ·   Disconnected", i + 1)
                } else {
                    format!(
                        "Client {}   ·   F{}   −{}",
                        i + 1,
                        c.step,
                        self.frame - c.step
                    )
                },
                chosen: self.selected == i + 1,
            });
        }
        ui.set_lab_instances(endpoints);
        ui.set_lab_waiting(
            self.polls < 8 && self.clients.iter().any(|c| c.online && c.outstanding > 0),
        );
        ui.set_lab_frame(self.frame as i64);
        ui.set_lab_bars(self.series.iter().cloned().collect());
        let current = self
            .selected
            .checked_sub(1)
            .and_then(|i| self.clients.get(i));
        ui.set_lab_client(current.is_some());
        ui.set_lab_connected(current.is_none_or(|c| c.online));
        ui.set_lab_control(self.controllers[self.selected].map_or(0, i64::from));
        let session = current.map_or(&self.host, |v| &v.session);
        let mut actors = vec![];
        let query = ui.get_lab_query().trim().to_lowercase();
        for p in &session.scene.objects {
            let name = format!(
                "#{}   {}",
                p.id,
                session.scene.label(p.id).unwrap_or(&p.kind)
            );
            if query.is_empty() || name.to_lowercase().contains(&query) {
                actors.push(crate::studio_ui::Entry {
                    slot: actors.len() as i64,
                    key: p.id.into(),
                    label: name,
                    chosen: self.actor == p.id,
                });
            }
        }
        ui.set_lab_actors(actors);
        let (w, h, scale) = super::dimensions(&self.map);
        ui.set_lab_dots(
            session
                .scene
                .objects
                .iter()
                .filter_map(|o| {
                    let [x, _, z] = session.position(o.id)?;
                    Some(crate::studio_ui::LabDot {
                        x: 198. + x * scale / w * 380.,
                        y: 110. + z * scale / h * 205.,
                        selected: o.id == self.actor,
                        key: i64::from(o.id),
                    })
                })
                .collect(),
        );
        let mut fields = vec![];
        for name in self.host.profile().names() {
            if let Some(inspect) = session.inspect(self.actor, name) {
                for (k, _, v) in inspect.iter() {
                    if fields.len() >= 512 {
                        break;
                    }
                    fields.push(crate::studio_ui::Entry {
                        key: fields.len() as i64,
                        slot: fields.len() as i64,
                        label: format!(
                            "{name}.{k}     =     {}",
                            v.chars().take(96).collect::<String>()
                        ),
                        chosen: false,
                    });
                }
            }
        }
        ui.set_lab_fields(fields);
        let pos = session.position(self.actor).unwrap_or_default();
        ui.set_lab_focus(format!(
            "#{}    X {:.2}    Y {:.2}    Z {:.2}    ·    F{}",
            self.actor,
            pos[0],
            pos[1],
            pos[2],
            session.runtime.app.time().tick
        ));
        let sum = |get: fn(&Client) -> u64| {
            current.map_or_else(|| self.clients.iter().map(get).sum::<u64>(), get)
        };
        let drift = current.map_or_else(
            || self.clients.iter().map(|c| c.drift).fold(0., f64::max),
            |c| c.drift,
        );
        ui.set_lab_retries(sum(|c| c.retries) as i64);
        ui.set_lab_rejoins(sum(|c| c.rejoins) as i64);
        ui.set_lab_up_dropped(sum(|c| c.uplink_lost) as i64);
        ui.set_lab_bytes(sum(|c| c.bytes) as i64);
        ui.set_lab_dropped(sum(|c| c.dropped) as i64);
        ui.set_lab_network(format!("UDP  127.0.0.1    ·    Packets in {}    Loss {}    Catch-up {}    Traffic {} B    Position error {:.4}",sum(|c|c.delivered),sum(|c|c.dropped),sum(|c|c.recovered),sum(|c|c.bytes),drift));
    }
}
impl Editor {
    pub(super) fn lab_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        index: i64,
    ) -> io::Result<&'static str> {
        if verb == "lab-stop" || verb == "lab-close" {
            self.lab = None;
            ui.set_lab_running(false);
            ui.set_lab_active(false);
            ui.set_lab_instances(vec![]);
            ui.set_lab_fields(vec![]);
            ui.set_lab_actors(vec![]);
            ui.set_lab_bars(vec![]);
            if verb == "lab-close" {
                ui.set_lab_open(false);
            }
            return Ok("Test instance closed, Level not written");
        }
        if self.peer.is_some() || ui.get_player() || self.session.is_some() {
            return Err(invalid("Stop play before starting local instances"));
        }
        if verb == "lab-open" {
            ui.set_lab_open(true);
            return Ok("Choose the client count and start multiplayer preview");
        }
        if !ui.get_lab_open() {
            return Err(invalid("Multiplayer window closed"));
        }
        let reg = self.inspector.profile();
        let status = match verb {
            "lab-start" => {
                let map = self.doc.current();
                self.inspector.validate(map)?;
                self.validate_plugins(map)?;
                super::workbench::motion::validate(map, &self.assets)?;
                self.lab = Some(Box::new(Lab::new(
                    map,
                    reg,
                    ui.get_lab_count().clamp(1, 3) as usize,
                    self.selected,
                )?));
                ui.set_lab_capture(String::new());
                ui.set_lab_active(true);
                ui.set_lab_running(false);
                "Independent world created. Press Step or Run"
            }
            _ => {
                let lab = self
                    .lab
                    .as_mut()
                    .ok_or_else(|| invalid("Start instances first"))?;
                match verb {
                    "lab-poll" => {
                        lab.polls = lab.polls.saturating_add(1);
                        let mut worst = 0;
                        for client in &mut lab.clients {
                            if !client.online {
                                continue;
                            }
                            client.receive(&lab.map)?;
                            worst = worst.max(lab.frame - client.step);
                        }
                        if let Some(bar) = lab.series.back_mut() {
                            bar.age = worst as i64;
                        }
                        "Network data received"
                    }
                    "lab-step" | "lab-clock" => {
                        if verb == "lab-clock" && !ui.get_lab_running() {
                            return Ok("Paused");
                        }
                        if let Err(error) = lab.step(Network::read(ui)) {
                            ui.set_lab_running(false);
                            return Err(error);
                        }
                        "Simulation step synced"
                    }
                    "lab-instance" if (index as usize) <= lab.clients.len() => {
                        lab.selected = index as usize;
                        "Inspection target switched"
                    }
                    "lab-actor" if lab.host.entity(index as u32).is_some() => {
                        lab.actor = index as u32;
                        "Reading instance ECS Component"
                    }
                    "lab-connect" if lab.selected > 0 => {
                        let i = lab.selected - 1;
                        if lab.clients[i].online {
                            let c = &mut lab.clients[i];
                            c.online = false;
                            c.pending = None;
                            c.queue.clear();
                            "Disconnect simulated, Other instances keep running"
                        } else {
                            lab.reconnect(i)?;
                            "Client rebuilt from host checkpoint"
                        }
                    }
                    "lab-possess" => {
                        let i = lab.selected;
                        if (i == 0 && lab.pending.is_some())
                            || (i != 0 && lab.clients[i - 1].pending.is_some())
                        {
                            return Err(invalid("Wait for pending input"));
                        }
                        if lab.controllers[i] == Some(lab.actor) {
                            lab.controllers[i] = None;
                            "Default controller restored"
                        } else {
                            if lab.controllers.contains(&Some(lab.actor)) {
                                return Err(invalid("Object assigned to another instance"));
                            }
                            if lab.map.scene.parent_id(lab.actor).is_some() {
                                return Err(invalid("Select a root object"));
                            }
                            lab.controllers[i] = Some(lab.actor);
                            "Input goes to the selected root"
                        }
                    }
                    "lab-input" => {
                        let cmd = match index {
                            0 => Request::Move([275, 240]),
                            1 => Request::Move([445, 240]),
                            2 => Request::Cast,
                            _ => return Err(invalid("Unknown input")),
                        };
                        let cmd = Input {
                            actor: lab.controllers[lab.selected],
                            command: cmd,
                        };
                        if lab.selected == 0 {
                            if lab.pending.is_some() {
                                return Err(invalid("Input pending"));
                            }
                            lab.pending = Some(cmd);
                        } else {
                            lab.clients[lab.selected - 1].input(
                                cmd,
                                lab.frame,
                                Network::read(ui),
                            )?;
                        }
                        "Input queued for a later step"
                    }
                    "lab-export" => {
                        ui.set_lab_capture(lab.export(self.file.path())?);
                        "Network samples exported"
                    }
                    "lab-filter" => "Filter updated",
                    _ => return Err(invalid("Unknown instance action")),
                }
            }
        };
        if let Some(lab) = &self.lab {
            lab.show(ui);
        }
        Ok(status)
    }
}
