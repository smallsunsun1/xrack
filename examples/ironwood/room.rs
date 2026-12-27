//! A trusted-LAN room has two armies, up to two independent commanders
//! per army, and read-only observers. The host sequences input at 20 Hz.
//! Reconnection replays missed batches, never serialized ECS handles.
use crate::{
    battle::Battle,
    duel::{Duel, Seat},
    link::Event,
    realm::House,
    skirmish::{Arena, Bot, Side},
};
use std::collections::VecDeque;
use std::{
    hash::{BuildHasher, RandomState},
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use xrack_game::network::VerifiedSteps;
const LEGACY: &[u8; 4] = b"IR01";
const PROTOCOL: &[u8; 4] = b"IR02";
const LIMIT: usize = 24;
const HISTORY: usize = 64 * 1024 * 1024;
const STEP: Duration = Duration::from_millis(50);
const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum)]
#[repr(u8)]
pub enum Station {
    West,
    East,
    WestSupport,
    EastSupport,
    Watch,
}
impl Station {
    pub fn name(self) -> &'static str {
        match self {
            Self::West => "West commander",
            Self::East => "East commander",
            Self::WestSupport => "West deputy",
            Self::EastSupport => "East deputy",
            Self::Watch => "Spectate",
        }
    }
}
fn invalid(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text)
}
fn token() -> u64 {
    RandomState::new().hash_one("ironwood-room").max(1)
}
fn read<const N: usize>(io: &mut impl Read) -> io::Result<[u8; N]> {
    let mut data = [0; N];
    io.read_exact(&mut data)?;
    Ok(data)
}
fn setup(s: &TcpStream) -> io::Result<()> {
    // On Darwin a connection accepted by the nonblocking listener inherits
    // O_NONBLOCK. The peer thread uses read_exact with a bounded timeout.
    s.set_nonblocking(false)?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(TIMEOUT))?;
    s.set_write_timeout(Some(TIMEOUT))
}
fn inputs(r: &mut impl Read) -> io::Result<Vec<Event>> {
    let n = read::<1>(r)?[0] as usize;
    if n > LIMIT {
        return Err(invalid("Too many room commands"));
    }
    (0..n)
        .map(|_| {
            Event::read(r).and_then(|e| {
                if e.duel_input() {
                    Ok(e)
                } else {
                    Err(invalid("Invalid room command"))
                }
            })
        })
        .collect()
}
type Commands = [Vec<Event>; 4];
#[derive(Clone, Copy)]
pub struct Rules {
    pub seed: u64,
    pub arena: Arena,
    pub houses: [House; 2],
}
impl Rules {
    fn encode(self, w: &mut impl Write) -> io::Result<()> {
        w.write_all(&self.seed.to_le_bytes())?;
        w.write_all(&[self.arena as u8, self.houses[0] as u8, self.houses[1] as u8])
    }
    fn decode(r: &mut impl Read) -> io::Result<Self> {
        let seed = u64::from_le_bytes(read(r)?);
        let [a, w, e] = read(r)?;
        let house = |n| House::from_index(f64::from(n)).ok_or_else(|| invalid("Invalid faction"));
        let arena = *Arena::ALL
            .get(usize::from(a))
            .ok_or_else(|| invalid("Invalid map"))?;
        Ok(Self {
            seed,
            arena,
            houses: [house(w)?, house(e)?],
        })
    }
}

struct Game {
    // Only the opt-in, loopback endurance host enables reinforcements.
    fighters_per_side: u16,
    replacements: u64,
    accepted: [u64; 4],
    duel: Duel,
    support: [Seat; 2],
}
impl Clone for Game {
    fn clone(&self) -> Self {
        let (game, ids) = self.duel.game.fork();
        Self {
            fighters_per_side: self.fighters_per_side,
            replacements: self.replacements,
            accepted: self.accepted,
            duel: Duel {
                game,
                side: self.duel.side,
                other: self.duel.other.fork(&ids),
            },
            support: self.support.each_ref().map(|s| s.fork(&ids)),
        }
    }
}
impl Game {
    fn new(r: Rules) -> Self {
        Self::scenario(r, 0)
    }
    fn scenario(r: Rules, fighters_per_side: u16) -> Self {
        let mut battle = Battle::skirmish(r.seed, r.arena, Bot::Passive);
        battle.set_houses(r.houses);
        if fighters_per_side > 0 {
            battle.pan = crate::battle::Pos(0., 0.);
            battle.zoom = 0.90;
            Self::reinforce(&mut battle, fighters_per_side);
        }
        Self {
            fighters_per_side,
            replacements: 0,
            accepted: [0; 4],
            support: Side::ALL.map(|s| Seat::assistant(&battle, s)),
            duel: Duel::new(battle, Side::West),
        }
    }
    fn reinforce(battle: &mut Battle, target: u16) -> u64 {
        use crate::battle::{Kind, Order, Pos};
        let mut bodies = battle.bodies();
        let mut added = 0;
        for side in Side::ALL {
            let mut active = bodies
                .iter()
                .filter(|u| {
                    u.kind.side() == Some(side)
                        && u.kind.mobile()
                        && !matches!(u.kind, Kind::Worker | Kind::Forager)
                })
                .count();
            // Identical world-space staging slots for all replicas. Honor
            // occupied cells and terrain even when an entire rank is lost.
            for slot in 0..160 {
                if active >= usize::from(target) {
                    break;
                }
                let origin = side.position(Pos(
                    -2.6 - (slot / 12) as f64 * 0.86,
                    (slot % 12) as f64 * 0.86 - 4.73,
                ));
                let base = match (slot + battle.tick as usize / 10) % 6 {
                    2 | 5 => Kind::Archer,
                    4 => Kind::Mystic,
                    _ => Kind::Guard,
                };
                let kind = side.unit(base);
                let radius = kind.radius();
                if !battle.surface.land(origin, radius)
                    || bodies
                        .iter()
                        .any(|u| !u.kind.air() && u.pos.dist(origin) < u.radius + radius + 0.035)
                {
                    continue;
                }
                let id = battle.spawn(kind, origin);
                if let Some(unit) = battle.edit(id) {
                    unit.command(Order::AttackMove(side.position(Pos(0.35, origin.1 * 0.28))));
                }
                bodies.push(crate::battle::Body {
                    id,
                    kind,
                    pos: origin,
                    radius,
                    complete: true,
                    stationary: false,
                });
                active += 1;
                added += 1;
            }
        }
        added
    }

    fn enter(&mut self, index: usize) {
        let b = &mut self.duel.game;
        if index % 2 == 1 {
            self.duel.other.exchange(b);
        }
        if index >= 2 {
            self.support[index % 2].controls(b);
        }
    }
    fn leave(&mut self, index: usize) {
        let b = &mut self.duel.game;
        if index >= 2 {
            self.support[index % 2].controls(b);
        }
        if index % 2 == 1 {
            self.duel.other.exchange(b);
        }
    }
    fn step(&mut self, orders: &Commands) -> u64 {
        self.step_measured(orders, None)
    }

    fn step_measured(
        &mut self,
        orders: &Commands,
        sample: Option<&mut crate::battle::BattleSample>,
    ) -> u64 {
        for (index, events) in orders.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
            if self.fighters_per_side > 0 {
                self.accepted[index] += events.len() as u64;
            }
            self.enter(index);
            for event in events {
                event.apply(&mut self.duel.game);
            }
            self.leave(index);
        }
        let b = &mut self.duel.game;
        if self.fighters_per_side > 0 && b.tick.is_multiple_of(10) {
            self.replacements += Self::reinforce(b, self.fighters_per_side);
        }
        b.step_measured(sample);
        self.duel.other.observe(b);
        for (seat, side) in self.support.iter_mut().zip(Side::ALL) {
            seat.prune(b, side);
        }
        self.duel.digest()
    }
}

#[derive(Default)]
struct Player {
    token: u64,
    sequence: u64,
    scheduled: u32,
    seen: Option<Instant>,
}
#[derive(Default)]
struct Stream {
    seats: [Player; 4],
    pending: Commands,
    history: Vec<Arc<[u8]>>,
    simulating: bool,
    bytes: usize,
    ended: bool,
}
impl Stream {
    fn players(&self) -> u8 {
        self.seats.iter().enumerate().fold(0, |mask, (i, p)| {
            if p.seen.is_some_and(|t| t.elapsed() < TIMEOUT) {
                mask | (1 << i)
            } else {
                mask
            }
        })
    }
    fn claim(&mut self, seat: usize, key: u64) -> bool {
        if seat == 4 {
            return true;
        }
        let Some(p) = self.seats.get_mut(seat) else {
            return false;
        };
        if key == 0 {
            return false;
        }
        if p.token != key {
            if p.seen
                .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
            {
                return false;
            }
            *p = Player {
                token: key,
                ..Player::default()
            };
            self.pending[seat].clear();
        }
        p.seen = Some(Instant::now());
        true
    }
    fn push(&mut self, seat: usize, key: u64, seq: u64, events: Vec<Event>) -> io::Result<()> {
        if seat == 4 && events.is_empty() {
            return Ok(());
        }
        let p = self
            .seats
            .get_mut(seat)
            .filter(|p| p.token == key)
            .ok_or_else(|| invalid("Seat unavailable"))?;
        p.seen = Some(Instant::now());
        if seq == p.sequence {
            return Ok(());
        }
        if seq != p.sequence + 1 || self.pending[seat].len() + events.len() > LIMIT {
            return Err(invalid("Invalid order sequence or count"));
        }
        self.pending[seat].extend(events);
        p.sequence = seq;
        // The simulation can be outside the lock with the previous batch.
        // An input accepted during that interval belongs to the following tick.
        p.scheduled = self.history.len() as u32 + 1 + u32::from(self.simulating);
        Ok(())
    }
}
struct Hub {
    fighters_per_side: u16,
    rules: Rules,
    id: u64,
    stopped: AtomicBool,
    connections: AtomicU8,
    stream: Mutex<Stream>,
}
impl Hub {
    fn lock(&self) -> io::Result<std::sync::MutexGuard<'_, Stream>> {
        self.stream
            .lock()
            .map_err(|_| io::Error::other("Room unavailable"))
    }
    fn serve(&self, mut socket: TcpStream) -> io::Result<()> {
        setup(&socket)?;
        let version = read::<4>(&mut socket)?;
        if &version != PROTOCOL && &version != LEGACY {
            return Err(invalid("Room version mismatch"));
        }
        let seat = read::<1>(&mut socket)?[0] as usize;
        let key = u64::from_le_bytes(read(&mut socket)?);
        let id = u64::from_le_bytes(read(&mut socket)?);
        if (id != 0 && id != self.id) || !self.lock()?.claim(seat, key) {
            socket.write_all(&[0])?;
            return Ok(());
        }
        socket.write_all(&[1])?;
        socket.write_all(&self.id.to_le_bytes())?;
        self.rules.encode(&mut socket)?;
        while !self.stopped.load(Ordering::Relaxed) {
            let offset = u32::from_le_bytes(read(&mut socket)?) as usize;
            let seq = u64::from_le_bytes(read(&mut socket)?);
            let events = inputs(&mut socket)?;
            let (mask, end, rows, scheduled) = {
                let mut state = self.lock()?;
                if offset > state.history.len() {
                    return Err(invalid("Invalid progress"));
                }
                state.push(seat, key, seq, events)?;
                let part = &state.history[offset..];
                (
                    state.players(),
                    state.ended && part.is_empty(),
                    part[..part.len().min(64)].to_vec(),
                    state.seats.get(seat).map_or(0, |p| p.scheduled),
                )
            };
            let mut data = vec![mask, end as u8, rows.len() as u8];
            if &version == PROTOCOL {
                data.extend(scheduled.to_le_bytes());
            }
            for row in rows {
                data.extend_from_slice(&row);
            }
            socket.write_all(&data)?;
        }
        Ok(())
    }
    fn run(self: Arc<Self>, listener: TcpListener) -> io::Result<()> {
        let mut game = Game::scenario(self.rules, self.fighters_per_side);
        let mut next = Instant::now() + STEP;
        while !self.stopped.load(Ordering::Relaxed) {
            if let Ok((peer, _)) = listener.accept()
                && self.connections.load(Ordering::Relaxed) < 12
            {
                let hub = self.clone();
                self.connections.fetch_add(1, Ordering::Relaxed);
                thread::Builder::new()
                    .name("room-peer".into())
                    .spawn(move || {
                        let _ = hub.serve(peer);
                        hub.connections.fetch_sub(1, Ordering::Relaxed);
                    })?;
            }
            if Instant::now() >= next {
                next = Instant::now() + STEP;
                let mut stream = self.lock()?;
                let mask = stream.players();
                if !stream.ended && mask & 5 != 0 && mask & 10 != 0 {
                    stream.simulating = true;
                    let commands = std::mem::take(&mut stream.pending);
                    drop(stream);
                    let digest = game.step(&commands);
                    let mut row = digest.to_le_bytes().to_vec();
                    for group in commands {
                        row.push(group.len() as u8);
                        for event in group {
                            event.write(&mut row)?;
                        }
                    }
                    let mut stream = self.lock()?;
                    stream.bytes += row.len();
                    stream.history.push(row.into());
                    stream.simulating = false;
                    stream.ended = stream.bytes >= HISTORY || !game.duel.game.result.is_empty();
                }
            }
            thread::sleep(Duration::from_millis(3));
        }
        Ok(())
    }
}
struct Host(Arc<Hub>);
impl Drop for Host {
    fn drop(&mut self) {
        self.0.stopped.store(true, Ordering::Relaxed);
    }
}
impl Host {
    fn start(addr: SocketAddr, rules: Rules) -> io::Result<(Self, SocketAddr)> {
        Self::start_scenario(addr, rules, 0)
    }
    fn start_scenario(
        addr: SocketAddr,
        rules: Rules,
        fighters_per_side: u16,
    ) -> io::Result<(Self, SocketAddr)> {
        if rules.arena == Arena::Custom {
            return Err(invalid("Rooms require a built-in map"));
        }
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let mut bound = listener.local_addr()?;
        if bound.ip().is_unspecified() {
            bound.set_ip(if bound.is_ipv4() {
                std::net::Ipv4Addr::LOCALHOST.into()
            } else {
                std::net::Ipv6Addr::LOCALHOST.into()
            });
        }
        let hub = Arc::new(Hub {
            fighters_per_side,
            rules,
            id: token(),
            stopped: AtomicBool::new(false),
            connections: AtomicU8::new(0),
            stream: Mutex::default(),
        });
        let task = hub.clone();
        thread::Builder::new()
            .name("room-authority".into())
            .spawn(move || {
                if let Err(e) = task.run(listener) {
                    eprintln!("Room stopped · {e}");
                }
            })?;
        Ok((Self(hub), bound))
    }
}

struct Connection {
    legacy: bool,
    addr: SocketAddr,
    key: u64,
    id: u64,
    station: Station,
}
impl Connection {
    fn connect(&mut self) -> io::Result<(TcpStream, Rules)> {
        match self.handshake() {
            Err(e)
                if self.id == 0
                    && !self.legacy
                    && matches!(
                        e.kind(),
                        io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset
                    ) =>
            {
                self.legacy = true;
                self.handshake()
            }
            result => result,
        }
    }
    fn handshake(&mut self) -> io::Result<(TcpStream, Rules)> {
        let mut s = TcpStream::connect_timeout(&self.addr, TIMEOUT)?;
        setup(&s)?;
        let mut hello = if self.legacy { LEGACY } else { PROTOCOL }.to_vec();
        hello.push(self.station as u8);
        hello.extend(self.key.to_le_bytes());
        hello.extend(self.id.to_le_bytes());
        s.write_all(&hello)?;
        if read::<1>(&mut s)? != [1] {
            return Err(invalid("Room changed or seat taken"));
        }
        self.id = u64::from_le_bytes(read(&mut s)?);
        let rules = Rules::decode(&mut s)?;
        Ok((s, rules))
    }
}
struct Update {
    accepted: Option<(usize, u32)>,
    mask: u8,
    ended: bool,
    rows: Vec<(u64, Commands)>,
}
impl Update {
    /// Network reads can include several steps. Preserve the unused tail
    /// when a headless comparison stops at a specific simulation tick.
    fn apply_until(
        &mut self,
        game: &mut Game,
        verified: &mut VerifiedSteps<Game, Commands>,
        stop_at: u32,
    ) -> io::Result<bool> {
        let count = self
            .rows
            .len()
            .min(stop_at.saturating_sub(game.duel.game.tick) as usize);
        for (expected, commands) in self.rows.drain(..count) {
            verified
                .confirm(game, expected, commands, Game::step)
                .map_err(|_| invalid("Room desynced after rollback, Stopped"))?;
        }
        if self.rows.is_empty() && self.ended && game.duel.game.result.is_empty() {
            return Err(invalid("Room history full"));
        }
        Ok(count > 0)
    }
}
#[cfg(test)]
fn exchange(s: &mut TcpStream, offset: u32, seq: u64, pending: &[Event]) -> io::Result<Update> {
    exchange_version(s, offset, seq, pending, false)
}
fn exchange_version(
    s: &mut TcpStream,
    offset: u32,
    seq: u64,
    pending: &[Event],
    legacy: bool,
) -> io::Result<Update> {
    let mut out = offset.to_le_bytes().to_vec();
    out.extend(seq.to_le_bytes());
    out.push(pending.len() as u8);
    for &e in pending {
        e.write(&mut out)?;
    }
    s.write_all(&out)?;
    let [mask, end, n] = read(s)?;
    let accepted = if legacy {
        None
    } else {
        let tick = u32::from_le_bytes(read(s)?);
        if tick == 0 && !pending.is_empty() {
            return Err(invalid("Host has not acknowledged order"));
        }
        (!pending.is_empty()).then_some((pending.len(), tick))
    };
    if n > 64 {
        return Err(invalid("Room update too long"));
    }
    let mut rows = Vec::new();
    for _ in 0..n {
        let digest = u64::from_le_bytes(read(s)?);
        let mut groups = Commands::default();
        for g in &mut groups {
            *g = inputs(s)?;
        }
        rows.push((digest, groups));
    }
    Ok(Update {
        accepted,
        mask,
        ended: end != 0,
        rows,
    })
}

pub struct Room {
    _host: Option<Host>,
    game: Game,
    verified: VerifiedSteps<Game, Commands>,
    speculation: bool,
    pending: VecDeque<(Event, Option<u32>)>,
    station: Station,
    view: usize,
    send: mpsc::SyncSender<Event>,
    receive: mpsc::Receiver<io::Result<Update>>,
    carry: Option<Update>,
    stop: Arc<AtomicBool>,
    retry: Arc<AtomicBool>,
    mask: u8,
}
impl Drop for Room {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Room {
    pub fn open(addr: SocketAddr, station: Station, rules: Option<Rules>) -> io::Result<Self> {
        let (host, addr) = if let Some(rules) = rules {
            let (server, bound) = Host::start(addr, rules)?;
            (Some(server), bound)
        } else {
            (None, addr)
        };
        Self::join(host, addr, station, 0)
    }
    fn join(
        host: Option<Host>,
        addr: SocketAddr,
        station: Station,
        fighters_per_side: u16,
    ) -> io::Result<Self> {
        let mut link = Connection {
            legacy: false,
            addr,
            station,
            key: token(),
            id: 0,
        };
        let (mut socket, rules) = link.connect()?;
        let speculation = !link.legacy && station != Station::Watch;
        let (send, inbox) = mpsc::sync_channel::<Event>(LIMIT);
        let (updates, receive) = mpsc::sync_channel(4);
        let stop = Arc::new(AtomicBool::new(false));
        let retry = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let waiting = retry.clone();
        thread::Builder::new()
            .name("room-input".into())
            .spawn(move || {
                let (mut offset, mut seq) = (0, 0);
                let mut pending = Vec::new();
                while !done.load(Ordering::Relaxed) {
                    if pending.is_empty() {
                        pending.extend(inbox.try_iter().take(LIMIT));
                        if !pending.is_empty() {
                            seq += 1;
                        }
                    }
                    match exchange_version(&mut socket, offset, seq, &pending, link.legacy) {
                        Ok(update) => {
                            pending.clear();
                            let n = update.rows.len();
                            let end = update.ended;
                            offset += n as u32;
                            waiting.store(false, Ordering::Relaxed);
                            if updates.send(Ok(update)).is_err() || end {
                                return;
                            }
                            if n < 64 {
                                thread::sleep(Duration::from_millis(50));
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                            let _ = updates.send(Err(e));
                            return;
                        }
                        Err(_) => {
                            waiting.store(true, Ordering::Relaxed);
                            let since = Instant::now();
                            loop {
                                if done.load(Ordering::Relaxed) {
                                    return;
                                }
                                thread::sleep(Duration::from_millis(350));
                                match link.connect() {
                                    Ok((new, _)) => {
                                        socket = new;
                                        break;
                                    }
                                    Err(e)
                                        if since.elapsed() > Duration::from_secs(24)
                                            || e.kind() == io::ErrorKind::InvalidData =>
                                    {
                                        let _ = updates.send(Err(e));
                                        return;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            })?;
        let game = if fighters_per_side == 0 {
            Game::new(rules)
        } else {
            Game::scenario(rules, fighters_per_side)
        };
        Ok(Self {
            _host: host,
            verified: VerifiedSteps::new(&game, 32),
            game,
            speculation,
            pending: VecDeque::new(),
            station,
            view: station as usize % 4,
            send,
            receive,
            carry: None,
            stop,
            retry,
            mask: 0,
        })
    }
    pub fn input(&mut self, event: Event) -> bool {
        if self.station == Station::Watch {
            return false;
        }
        if !event.duel_input()
            || self.pending.len() >= LIMIT * 2
            || self.send.try_send(event).is_err()
        {
            return false;
        }
        if self.speculation {
            self.pending.push_back((event, None));
        }
        true
    }
    pub fn cycle(&mut self) {
        if self.station == Station::Watch {
            self.view = (self.view + 1) % 4;
        }
    }
    pub fn view<T>(&mut self, render: impl FnOnce(&Battle) -> T) -> T {
        if !self.pending.is_empty() {
            // Only the local view sees pending input. The canonical world and
            // all digest comparisons stay at the last host-confirmed tick.
            let mut preview = self.game.clone();
            preview.enter(self.view);
            for &(input, _) in &self.pending {
                input.apply(&mut preview.duel.game);
            }
            return render(&preview.duel.game);
        }
        self.game.enter(self.view);
        let v = render(&self.game.duel.game);
        self.game.leave(self.view);
        v
    }
    #[allow(
        dead_code,
        reason = "only the headless match checker reports the digest"
    )]
    pub fn digest(&self) -> u64 {
        self.game.duel.digest()
    }
    pub fn label(&self) -> String {
        if self.verified.repairs() > 0 {
            return format!(
                "{} · Corrected {} times",
                self.station.name(),
                self.verified.repairs()
            );
        }
        if self.station == Station::Watch {
            format!(
                "Spectate · {}  F6",
                ["West leader", "East leader", "West deputy", "East deputy"][self.view]
            )
        } else {
            format!(
                "{} · {} players",
                self.station.name(),
                self.mask.count_ones()
            )
        }
    }
    pub fn notice(&self) -> Option<&'static str> {
        if self.retry.load(Ordering::Relaxed) {
            Some("Connection lost, Reconnecting…")
        } else if self.mask & 5 == 0 || self.mask & 10 == 0 {
            Some("Waiting for both commanders · One deputy per side")
        } else {
            None
        }
    }
    pub fn poll(&mut self) -> io::Result<bool> {
        self.poll_until(u32::MAX)
    }
    pub fn poll_until(&mut self, stop_at: u32) -> io::Result<bool> {
        let mut changed = false;
        for _ in 0..4 {
            if self.game.duel.game.tick >= stop_at {
                break;
            }
            let mut update = if let Some(tail) = self.carry.take() {
                tail
            } else if let Ok(result) = self.receive.try_recv() {
                result?
            } else {
                break;
            };
            changed |= self.mask != update.mask;
            self.mask = update.mask;
            if let Some((count, tick)) = update.accepted.take() {
                let mut waiting = self.pending.iter_mut().filter(|(_, at)| at.is_none());
                for _ in 0..count {
                    let (_, at) = waiting
                        .next()
                        .ok_or_else(|| invalid("Command acknowledgment count mismatch"))?;
                    *at = Some(tick);
                }
            }
            changed |= update.apply_until(&mut self.game, &mut self.verified, stop_at)?;
            let tick = self.game.duel.game.tick;
            while self
                .pending
                .front()
                .is_some_and(|(_, at)| at.is_some_and(|n| n <= tick))
            {
                self.pending.pop_front();
                changed = true;
            }
            if !update.rows.is_empty() {
                self.carry = Some(update);
                break;
            }
        }
        Ok(changed)
    }
}

// A separate, process-local load driver. The network protocol stays unchanged:
// the same fixed scenario is installed independently in the authority and all
// replicas. Never expose these rules on the LAN.
#[allow(
    dead_code,
    reason = "native window bench, shared module with headless tests"
)]
pub(crate) mod endurance {
    use super::*;
    use crate::battle::{Kind, Pos};
    use std::sync::atomic::AtomicU32;

    #[derive(Default)]
    struct Peers {
        done: AtomicBool,
        failed: AtomicBool,
        ticks: [AtomicU32; 3],
        repairs: [AtomicU32; 3],
    }
    pub(crate) struct Match {
        west: Room,
        peers: Arc<Peers>,
        drivers: Vec<thread::JoinHandle<()>>,
        next: u32,
    }
    impl Drop for Match {
        fn drop(&mut self) {
            self.peers.done.store(true, Ordering::Release);
            for driver in self.drivers.drain(..) {
                let _ = driver.join();
            }
        }
    }
    fn orders(client: &mut Room, next: &mut u32) -> io::Result<()> {
        let tick = client.game.duel.game.tick;
        if tick < *next || client.mask != 15 {
            return Ok(());
        }
        let index = client.station as u32;
        *next = tick + 80 + index * 7;
        for command in commands(index, tick)? {
            if !client.input(command) {
                return Err(invalid("Benchmark input could not be queued"));
            }
        }
        Ok(())
    }

    fn commands(index: u32, tick: u32) -> io::Result<Vec<Event>> {
        let p = Pos(0., if tick / 100 % 2 == 0 { 0.85 } else { -0.85 });
        let keys: &[&str] = if index < 2 {
            if tick < 60 {
                &["f1", "k", "q", "map"]
            } else {
                &["f1", "q", "map"]
            }
        } else {
            &["all-army", "a", "map-order", "map"]
        };
        keys.iter()
            .map(|key| {
                Event::input(key, Pos::default(), p)
                    .ok_or_else(|| invalid("Unknown benchmark command"))
            })
            .collect()
    }
    fn rules(n: u16) -> io::Result<Rules> {
        if !(8..=96).contains(&n) {
            return Err(invalid("Expected 8 to 96 fighters per side"));
        }
        Ok(Rules {
            seed: 33471,
            arena: Arena::Ford,
            houses: [House::Grove, House::Ember],
        })
    }

    pub(crate) trait Source {
        fn advance(&mut self, sample: Option<&mut crate::battle::BattleSample>)
        -> io::Result<bool>;
        fn battle(&self) -> &Battle;
        fn report(&self, _elapsed: Duration, _visible: usize) {}
    }

    /// Same simulation as the room, with deterministic arrival steps for pixel tests.
    pub(crate) struct Replay {
        game: Game,
        next: [u32; 4],
    }
    impl Replay {
        #[cfg(not(target_family = "wasm"))]
        pub(crate) fn threaded(
            n: u16,
        ) -> io::Result<xrack_game::simulation::SimulationThread<(), io::Result<(u32, u64)>>>
        {
            xrack_game::simulation::SimulationThread::spawn(
                std::num::NonZeroUsize::new(2).unwrap_or(std::num::NonZeroUsize::MIN),
                move || {
                    let mut simulation = Self::start(n)?;
                    Ok(move |()| {
                        let mut sample = crate::battle::BattleSample::default();
                        simulation
                            .advance(Some(&mut sample))
                            .map(|_| (sample.tick, sample.digest))
                    })
                },
            )
        }
        pub(crate) fn start(n: u16) -> io::Result<Self> {
            Ok(Self {
                game: Game::scenario(rules(n)?, n),
                next: [0, 0, 10, 20],
            })
        }
    }
    impl Source for Replay {
        fn battle(&self) -> &Battle {
            &self.game.duel.game
        }
        fn advance(
            &mut self,
            mut sample: Option<&mut crate::battle::BattleSample>,
        ) -> io::Result<bool> {
            let tick = self.battle().tick;
            let mut batch = Commands::default();
            for (index, next) in self.next.iter_mut().enumerate() {
                if tick >= *next {
                    batch[index] = commands(index as u32, tick)?;
                    *next = tick + 80 + index as u32 * 7;
                }
            }
            let digest = self.game.step_measured(&batch, sample.as_deref_mut());
            if let Some(row) = sample {
                row.digest = digest;
            }
            Ok(true)
        }
    }
    impl Match {
        pub(crate) fn start(n: u16) -> io::Result<Self> {
            let rules = rules(n)?;
            let (host, addr) =
                Host::start_scenario(SocketAddr::from(([127, 0, 0, 1], 0)), rules, n)?;
            let west = Room::join(Some(host), addr, Station::West, n)?;
            let mut m = Self {
                west,
                peers: Arc::default(),
                drivers: Vec::new(),
                next: 0,
            };
            for (index, station) in [Station::East, Station::WestSupport, Station::EastSupport]
                .into_iter()
                .enumerate()
            {
                let peers = m.peers.clone();
                let worker = thread::Builder::new()
                    .name(format!("ironwood-{station:?}"))
                    .spawn(move || {
                        let run = || -> io::Result<()> {
                            let mut client = Room::join(None, addr, station, n)?;
                            let mut next = 10 * index as u32;
                            while !peers.done.load(Ordering::Acquire) {
                                client.poll()?;
                                orders(&mut client, &mut next)?;
                                peers.ticks[index]
                                    .store(client.game.duel.game.tick, Ordering::Relaxed);
                                peers.repairs[index]
                                    .store(client.verified.repairs() as u32, Ordering::Relaxed);
                                thread::sleep(Duration::from_millis(8));
                            }
                            Ok(())
                        };
                        if let Err(e) = run() {
                            if !peers.done.load(Ordering::Acquire) {
                                eprintln!("ironwood peer {station:?} failed: {e}");
                                peers.failed.store(true, Ordering::Release);
                            }
                        }
                    })?;
                m.drivers.push(worker);
            }
            Ok(m)
        }
    }
    impl Source for Match {
        fn advance(
            &mut self,
            _sample: Option<&mut crate::battle::BattleSample>,
        ) -> io::Result<bool> {
            if self.peers.failed.load(Ordering::Acquire)
                || self.drivers.iter().any(thread::JoinHandle::is_finished)
            {
                return Err(invalid("A benchmark peer stopped"));
            }
            let before = self.west.game.duel.game.tick;
            self.west.poll()?;
            orders(&mut self.west, &mut self.next)?;
            if !self.battle().result.is_empty() {
                return Err(invalid("Benchmark match ended before deadline"));
            }
            Ok(self.battle().tick != before)
        }
        fn battle(&self) -> &Battle {
            &self.west.game.duel.game
        }
        fn report(&self, elapsed: Duration, visible: usize) {
            let b = self.battle();
            let mut fighters = [0; 2];
            for (_, u) in b.units() {
                if let Some(side) = u.kind.side()
                    && u.kind.mobile()
                    && !matches!(u.kind, Kind::Worker | Kind::Forager)
                {
                    fighters[usize::from(side == Side::East)] += 1;
                }
            }
            let ticks = self
                .peers
                .ticks
                .each_ref()
                .map(|v| v.load(Ordering::Relaxed));
            let repairs = self
                .peers
                .repairs
                .iter()
                .map(|v| u64::from(v.load(Ordering::Relaxed)))
                .sum::<u64>()
                + self.west.verified.repairs() as u64;
            let orders = self.west.game.accepted;
            eprintln!(
                "match,{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                elapsed.as_millis(),
                b.tick,
                self.west.mask,
                ticks[0],
                ticks[1],
                ticks[2],
                repairs,
                fighters[0],
                fighters[1],
                visible,
                b.bolts.len(),
                b.numbers.len(),
                self.west.game.replacements,
                orders[0],
                orders[1],
                orders[2],
                orders[3],
                self.west.digest()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::{Kind, Pos};
    fn event(s: &str) -> Event {
        Event::input(s, Pos::default(), Pos::default()).unwrap()
    }
    fn rules() -> Rules {
        Rules {
            seed: 5,
            arena: Arena::Ford,
            houses: [House::Grove, House::Ember],
        }
    }
    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn independent_replay_matches_every_local_tick() -> io::Result<()> {
        use super::endurance::{Replay, Source};
        let mut local = Replay::start(96)?;
        let mut remote = Replay::threaded(96)?;
        for _ in 0..40 {
            remote.try_step(()).unwrap();
            remote.try_step(()).unwrap();
            for _ in 0..2 {
                local.advance(None)?;
                assert_eq!(
                    remote.receive().unwrap()?,
                    (local.battle().tick, Duel::battle_digest(local.battle()))
                );
            }
        }
        Ok(())
    }

    #[test]
    fn measured_replay_tracks_live_navigation_and_combat_without_changing_the_game()
    -> io::Result<()> {
        use super::endurance::{Replay, Source};
        let mut plain = Replay::start(96)?;
        let mut traced = Replay::start(96)?;
        let mut overlap = 0;
        let mut reused = 0;
        for tick in 1..=78 {
            let mut frame = crate::battle::BattleSample::default();
            assert!(plain.advance(None)?);
            assert!(traced.advance(Some(&mut frame))?);
            assert_eq!(frame.tick, tick);
            assert_eq!(Duel::battle_digest(plain.battle()), frame.digest);
            assert!(frame.moved <= frame.routes && frame.searches <= frame.routes);
            assert!(frame.reused_grids <= frame.searches);
            reused += frame.reused_grids;
            assert!(frame.search_ns <= frame.routing_ns && frame.routing_ns <= frame.actor_ns);
            if tick >= 36
                && frame.mobile >= 160
                && frame.moved > 0
                && frame.searches > 0
                && frame.strikes + frame.damage_events > 0
            {
                overlap += 1;
            }
        }
        assert!(
            reused > 0 && overlap >= 32,
            "expected a sustained mixed workload, got {overlap} ticks"
        );
        Ok(())
    }

    #[test]
    fn reinforcement_scenario_keeps_replicas_and_normal_rooms_separate() {
        let mut standard = Game::new(rules());
        let count = standard.duel.game.bodies().len();
        let mut exercise = Game::scenario(rules(), 32);
        let mut replica = Game::scenario(rules(), 32);
        assert!(exercise.duel.game.bodies().len() > count);
        for t in 0..130 {
            let mut inputs = Commands::default();
            if t == 2 {
                for commands in &mut inputs {
                    commands.push(event("map"));
                }
            }
            assert_eq!(exercise.step(&inputs), replica.step(&inputs));
            if t == 61 {
                replica = exercise.clone();
            }
            standard.step(&inputs);
        }
        assert_eq!(exercise.accepted, [1; 4]);
        assert!(exercise.replacements > 0);
        assert_eq!(standard.replacements, 0);
        assert_eq!(standard.accepted, [0; 4]);
        assert!(endurance::Match::start(7).is_err());
        assert!(endurance::Match::start(97).is_err());
    }
    #[test]
    fn assistants_share_the_army_but_not_selection_camera_or_control_groups() {
        let mut game = Game::new(rules());
        let mut replica = Game::new(rules());
        let orders = [
            vec![event("home"), event("w")],
            vec![event("home"), event("u")],
            vec![event("f1"), event("t"), event("save3")],
            vec![event("2"), event("save3")],
        ];
        assert_eq!(game.step(&orders), replica.step(&orders));
        for i in [3, 2, 0, 1] {
            let digest = game.duel.digest();
            game.enter(i);
            let b = &game.duel.game;
            assert_eq!(b.blue.gold, if i % 2 == 0 { 160 } else { 90 });
            assert_eq!(b.picked.len(), if i < 2 { 1 } else { 2 });
            assert_eq!(b.groups[0].len(), if i < 2 { 0 } else { 2 });
            assert_eq!(
                b.focused(),
                Some([Kind::Keep, Kind::Keep, Kind::Champion, Kind::Worker][i])
            );
            game.leave(i);
            assert_eq!(game.duel.digest(), digest);
        }
        for _ in 0..100 {
            assert_eq!(
                game.step(&Commands::default()),
                replica.step(&Commands::default())
            );
        }
    }
    #[test]
    fn batched_updates_stop_at_the_requested_tick_and_retain_the_tail() -> io::Result<()> {
        let mut authority = Game::new(rules());
        let mut replica = Game::new(rules());
        let mut journal = VerifiedSteps::new(&replica, 3);
        let mut update = Update {
            accepted: None,
            mask: 3,
            ended: false,
            rows: vec![],
        };
        for i in 0..5 {
            let mut commands = Commands::default();
            if i == 2 {
                commands[0] = vec![event("home"), event("w")];
            }
            update.rows.push((authority.step(&commands), commands));
        }
        assert!(update.apply_until(&mut replica, &mut journal, 2)?);
        assert_eq!(replica.duel.game.tick, 2);
        assert_eq!(replica.duel.game.blue.gold, 185);
        assert_eq!(update.rows.len(), 3);
        assert!(!update.apply_until(&mut replica, &mut journal, 2)?);
        assert!(update.apply_until(&mut replica, &mut journal, 5)?);
        assert_eq!(replica.duel.game.blue.gold, 160);
        assert!(update.rows.is_empty());
        assert_eq!(replica.duel.digest(), authority.duel.digest());
        Ok(())
    }

    #[test]
    fn checkpoint_restores_squads_and_recovers_drift_after_training() -> io::Result<()> {
        let mut host = Game::new(rules());
        let mut replica = Game::new(rules());
        let mut journal = VerifiedSteps::new(&replica, 32);
        for step in 1..=160 {
            let mut orders = Commands::default();
            if step == 1 {
                orders[0] = vec![event("home"), event("w")];
                orders[1] = vec![event("home"), event("u")];
                orders[2] = vec![event("f1"), event("t"), event("save3")];
                orders[3] = vec![event("2"), event("save3")];
            }
            if step == 40 || step == 100 {
                replica.duel.game.blue.gold += 1234;
            }
            let expected = host.step(&orders);
            journal.confirm(&mut replica, expected, orders, Game::step)?;
            assert_eq!(replica.duel.digest(), expected);
            for index in [0, 1, 2, 3] {
                replica.enter(index);
                host.enter(index);
                let b = &replica.duel.game;
                assert_eq!(b.focused(), host.duel.game.focused());
                assert!(
                    b.picked
                        .iter()
                        .chain(b.groups.iter().flatten())
                        .all(|&e| b.world.contains(e))
                );
                host.leave(index);
                replica.leave(index);
            }
        }
        assert_eq!(journal.repairs(), 2);
        let verified = replica.duel.digest();
        assert!(
            journal
                .confirm(&mut replica, 0, Commands::default(), Game::step)
                .is_err()
        );
        assert_eq!(replica.duel.digest(), verified);
        Ok(())
    }

    #[test]
    fn local_preview_uses_acknowledged_tick_and_does_not_double_charge() -> io::Result<()> {
        let (_host, addr) = Host::start("127.0.0.1:0".parse().unwrap(), rules())?;
        let mut west = Room::open(addr, Station::West, None)?;
        assert!(west.input(event("home")));
        assert!(west.input(event("w")));
        assert_eq!(west.view(|b| b.blue.gold), 160);
        assert_eq!(west.game.duel.game.blue.gold, 185);
        let mut east = Room::open(addr, Station::East, None)?;
        let mut watch = Room::open(addr, Station::Watch, None)?;
        assert!(!watch.input(event("w")));
        let start = Instant::now();
        while west.game.duel.game.tick < 8
            || east.game.duel.game.tick < 8
            || watch.game.duel.game.tick < 8
        {
            for client in [&mut west, &mut east, &mut watch] {
                client.poll_until(8)?;
            }
            assert_eq!(west.view(|b| b.blue.gold), 160);
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(west.pending.is_empty());
        assert_eq!(west.game.duel.game.blue.gold, 160);
        assert_eq!(west.digest(), east.digest());
        assert_eq!(watch.digest(), west.digest());
        Ok(())
    }

    #[test]
    fn scheduling_reserves_the_step_already_in_progress() -> io::Result<()> {
        let mut stream = Stream::default();
        assert!(stream.claim(0, 123));
        stream.simulating = true;
        stream.push(0, 123, 1, vec![event("home")])?;
        assert_eq!(stream.seats[0].scheduled, 2);
        stream.simulating = false;
        stream.push(0, 123, 1, vec![event("home")])?;
        assert_eq!(stream.seats[0].scheduled, 2);
        assert_eq!(stream.pending[0].len(), 1);
        Ok(())
    }

    #[test]
    fn broken_stream_rejoins_from_last_complete_step_without_duplicate_payment() -> io::Result<()> {
        let (_host, addr) = Host::start("127.0.0.1:0".parse().unwrap(), rules())?;
        let mut west = Connection {
            legacy: false,
            addr,
            station: Station::West,
            id: 0,
            key: token(),
        };
        let mut east = Connection {
            legacy: false,
            addr,
            station: Station::East,
            id: 0,
            key: token(),
        };
        let (mut w, _) = west.connect()?;
        let (_e, _) = east.connect()?;
        let mut duplicate = Connection {
            legacy: false,
            addr,
            station: Station::West,
            id: 0,
            key: token(),
        };
        assert!(duplicate.connect().is_err());
        let requests = [event("home"), event("w")];
        let scheduled = exchange(&mut w, 0, 1, &requests)?.accepted;
        assert!(scheduled.is_some());
        drop(w);
        thread::sleep(Duration::from_millis(220));
        let (mut reconnected, _) = west.connect()?;
        let replay = exchange(&mut reconnected, 0, 1, &requests)?;
        assert_eq!(replay.accepted, scheduled);
        assert!(replay.rows.len() >= 2);
        let mut recovered = Game::new(rules());
        for (digest, packet) in &replay.rows {
            assert_eq!(recovered.step(packet), *digest);
        }
        assert_eq!(recovered.duel.game.blue.gold, 160);
        let mut spectator = Connection {
            legacy: false,
            addr,
            station: Station::Watch,
            id: 0,
            key: token(),
        };
        let (mut s, _) = spectator.connect()?;
        assert!(exchange(&mut s, 0, 1, &requests).is_err());
        let (mut s, _) = spectator.connect()?;
        let rows = exchange(&mut s, 0, 0, &[])?.rows;
        assert!(rows.starts_with(&replay.rows));
        assert!(inputs(&mut &[255][..]).is_err());
        spectator.legacy = true;
        let (mut legacy, _) = spectator.connect()?;
        assert!(
            exchange_version(&mut legacy, 0, 0, &[], true)?
                .rows
                .starts_with(&replay.rows)
        );
        Ok(())
    }
}
