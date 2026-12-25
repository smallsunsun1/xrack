//! Authoritative remote play. Only the host assigns actors and advances time.
//! Checkpoints carry the authored map identity as well as the live roster.
use super::{Input, Request, Session, invalid};
use crate::GameProfile;
use crate::desktop::{Editor, SceneScope, Studio};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, net::SocketAddr, path::Path, time::Duration};
use xrack_game::{
    replication::{MAX_FRAME_BYTES, NetId},
    save::SceneSave,
    transport::{Channel, Event, Identity, Listener},
};

// Versioned message kinds. Older clients fail during the handshake instead
// of silently interpreting an acknowledgement as checkpoint bytes.
const SNAPSHOT: u8 = 90;
const INPUT: u8 = 91;
const STEP: u8 = 92;
const RESYNC: u8 = 83;
const REJECT: u8 = 84;
const REWIND: u8 = 93;
const REPLAY: u8 = 94;
const WINDOW: usize = 32;
// Cold solver caches cannot reproduce a motor mid-flight. For the first
// seconds of a physical scene keep the initial state even before peers join.
const WARMUP: usize = 160;
const MAX_TAPE: u64 = 8 << 20;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplayTape {
    format: u8,
    base: SceneSave,
    steps: Vec<Vec<Input>>,
    checks: Vec<[u8; 32]>,
}
impl ReplayTape {
    fn replay(&self, editor: &Editor, verify: bool) -> io::Result<(Session, Vec<[u8; 32]>)> {
        if self.format != 1
            || self.steps.is_empty()
            || self.steps.len() > WARMUP
            || self.steps.iter().any(|s| s.len() > 16)
            || (verify && self.checks.len() != self.steps.len())
        {
            return Err(invalid("Replay version, invalid step or digest count"));
        }
        let map = editor.doc.current();
        let reg = editor.inspector.profile();
        let mut session = reg.restore(map, &self.base, Default::default())?;
        // Recreate the original spawn order, broad phase and controller
        // state when the authoritative base is the beginning of the scene.
        if session.runtime.app.time().tick == 0 {
            let cold = reg.start(map, Default::default())?;
            if cold.checkpoint(map)?.state_digest()? != self.base.state_digest()? {
                return Err(invalid("Frame 0 does not match the initial project state"));
            }
            session = cold;
        } else if self.steps.len() > WINDOW {
            return Err(invalid("Mid-session checkpoints replay up to 32 steps"));
        }
        let mut checks = Vec::with_capacity(self.steps.len());
        for (i, inputs) in self.steps.iter().enumerate() {
            for &input in inputs {
                let id = input
                    .actor
                    .ok_or_else(|| invalid("Missing replay input source"))?;
                if !map
                    .objects
                    .iter()
                    .any(|p| p.id == id && p.kind == "spawn" && map.scene.parent_id(id).is_none())
                {
                    return Err(invalid("Invalid replay actor"));
                }
                input.apply(&mut session, map)?;
            }
            xrack_game::GameSession::step_checked(&mut session).map_err(io::Error::other)?;
            let digest = session.checkpoint(map)?.state_digest()?;
            if verify && self.checks[i] != digest {
                return Err(invalid(&format!(
                    "First replay difference at frame {}",
                    session.runtime.app.time().tick
                )));
            }
            checks.push(digest);
        }
        Ok((session, checks))
    }
    fn write(&self, path: &Path) -> io::Result<()> {
        use std::io::Write;
        let data = serde_json::to_vec(self)?;
        if data.len() as u64 > MAX_TAPE {
            return Err(invalid("Replay file exceeds limit"));
        }
        let dir = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&data)?;
        file.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }
}
pub fn verify_replay(root: &Path, path: &Path) -> io::Result<u64> {
    verify_replay_with_profile(root, path, &GameProfile::new()?)
}
pub fn verify_replay_with_profile(
    root: &Path,
    path: &Path,
    profile: &GameProfile,
) -> io::Result<u64> {
    use std::io::Read;
    let mut data = vec![];
    let f = std::fs::File::open(path)?;
    if !f.metadata()?.is_file() {
        return Err(invalid("Replay file required"));
    }
    f.take(MAX_TAPE + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_TAPE {
        return Err(invalid("Replay file too large"));
    }
    #[derive(Deserialize)]
    struct Header {
        format: u8,
    }
    if serde_json::from_slice::<Header>(&data)?.format == crate::play::ActionReplay::FORMAT {
        let tape = crate::play::ActionReplay::decode(&data)?;
        let mut editor = open(root, profile)?;
        let index = editor
            .levels
            .catalog
            .names()
            .iter()
            .position(|n| n == tape.scene())
            .ok_or_else(|| invalid("Recorded scene is missing from the project"))?;
        editor.switch_level(index)?;
        let scene = editor.doc.current();
        let mut session =
            editor
                .inspector
                .profile()
                .start_level(tape.scene(), scene, Default::default())?;
        let ticks = tape.ticks();
        session.replay_actions(
            &editor.levels.catalog.names()[index],
            std::sync::Arc::new(tape),
        )?;
        for _ in 0..ticks {
            xrack_game::GameSession::step_checked(&mut session).map_err(io::Error::other)?;
        }
        return Ok(session.runtime.app.time().tick);
    }
    let tape: ReplayTape = serde_json::from_slice(&data)?;
    SceneSave::decode(&tape.base.encode()?)?;
    let (session, _) = tape.replay(&open(root, profile)?, true)?;
    Ok(session.runtime.app.time().tick)
}
pub fn record_replay(root: &Path, path: &Path, steps: u32) -> io::Result<()> {
    record_replay_with_profile(root, path, steps, &GameProfile::new()?)
}
pub fn record_replay_with_profile(
    root: &Path,
    path: &Path,
    steps: u32,
    profile: &GameProfile,
) -> io::Result<()> {
    if !(1..=WARMUP as u32).contains(&steps) {
        return Err(invalid(
            "Recording from scene start requires 1 to 160 steps",
        ));
    }
    let editor = open(root, profile)?;
    let map = editor.doc.current();
    let mut session = editor.inspector.profile().start(map, Default::default())?;
    let mut tape = ReplayTape {
        format: 1,
        base: session.checkpoint(map)?,
        steps: vec![vec![]; steps as usize],
        checks: vec![],
    };
    for _ in 0..steps {
        session.step().map_err(io::Error::other)?;
        tape.checks.push(session.checkpoint(map)?.state_digest()?);
    }
    tape.write(path)
}
const PROBE: u8 = 85;
const ECHO: u8 = 86;
const AUDIT_WIDTH: usize = 8;
const PERIOD: Duration = Duration::from_millis(20);
const TIMEOUT: Duration = Duration::from_secs(12);

const MAX_INPUTS: usize = 24;
const PREDICTION_STEPS: u64 = 8;
#[derive(Serialize, Deserialize, Clone, Copy)]
struct Sequenced {
    serial: u64,
    command: Request,
}

#[derive(Default)]
struct Prediction {
    sent: u64,
    ack: u64,
    local_step: u64,
    pending: std::collections::VecDeque<(u64, Sequenced)>,
    disabled: bool,
    replayed: u64,
}
impl Prediction {
    fn confirm(&mut self, serial: u64) -> io::Result<()> {
        if serial < self.ack || serial > self.sent {
            return Err(invalid("Invalid server acknowledgment"));
        }
        self.ack = serial;
        while self
            .pending
            .front()
            .is_some_and(|(_, cmd)| cmd.serial <= serial)
        {
            self.pending.pop_front();
        }
        Ok(())
    }
    // Roll back to the latest authoritative position and replay only the
    // unacknowledged planar movement. No callbacks or skill effects run here.
    fn replay(&mut self, s: &Session, id: u32) -> Option<[f64; 2]> {
        if self.disabled || self.pending.is_empty() {
            return None;
        }
        let e = s.entity(id)?;
        let world = &s.runtime.app.world;
        if world.has::<xrack_game::physics::CharacterMotor>(e)
            || world.has::<xrack_game::physics::Body>(e)
            || world
                .get::<xrack_game::combat::Vitals>(e)
                .is_some_and(|v| !v.alive())
        {
            return None;
        }
        let [x, _, z] = s.position(id)?;
        let mut p = [x, z];
        let mut target = None;
        let mut steps = 0;
        let mut inputs = self.pending.iter().peekable();
        let first = self.pending.front()?.0;
        // Commands queued during one UI frame occupy successive host steps.
        let limit = first.saturating_add(PREDICTION_STEPS - 1).min(
            self.local_step
                .max(first.saturating_add(self.pending.len() as u64 - 1)),
        );
        for step in first..=limit {
            if inputs.peek().is_some_and(|(at, _)| *at <= step)
                && let Some((
                    _,
                    Sequenced {
                        command: Request::Move([x, z]),
                        ..
                    },
                )) = inputs.next()
            {
                target = Some([(f64::from(*x) - 360.) / 20., (f64::from(*z) - 240.) / 20.]);
            }
            if let Some(dest) = target {
                p = crate::desktop::play::walk_step(p, dest);
                steps += 1;
            }
        }
        self.replayed += steps;
        (steps > 0).then_some(p)
    }
}

#[derive(Serialize, Deserialize)]
struct Tick {
    acknowledgements: Vec<(u32, u64)>,
    number: u64,
    commands: Vec<Input>,
    players: Vec<ActorSample>,
    peers: usize,
}

// Always sample controlled actors and rotate a bounded window through the
// authored roster. A field discrepancy is compared on the exact same tick.
#[derive(Serialize, Deserialize)]
struct ActorSample {
    id: u32,
    position: Option<[f64; 3]>,
    stats: Option<[u32; 6]>,
    transform: Option<[i32; 4]>,
    animation: Option<[u32; 2]>,
}
impl ActorSample {
    fn capture(s: &Session, id: u32) -> Self {
        let w = &s.runtime.app.world;
        let e = s.entity(id);
        Self {
            id,
            position: s.position(id),
            stats: e
                .and_then(|e| w.get::<xrack_game::combat::Vitals>(e))
                .map(|v| {
                    [
                        v.health,
                        v.mana,
                        v.shield.amount,
                        v.shield.remaining,
                        v.cooldown,
                        v.casting,
                    ]
                }),
            transform: e
                .and_then(|e| w.get::<crate::desktop::play::Appearance>(e))
                .map(|v| [v.yaw, v.pitch, v.roll, v.scale]),
            animation: e
                .and_then(|e| w.get::<xrack_game::animation::Player>(e))
                .map(|v| [v.node, v.ticks]),
        }
    }
    fn difference(&self, s: &Session) -> Option<String> {
        let other = Self::capture(s, self.id);
        match (self.position, other.position) {
            (Some(a), Some(b)) => {
                for (i, (x, y)) in a.into_iter().zip(b).enumerate() {
                    if !y.is_finite() || (x - y).abs() > 0.001 {
                        return Some(format!("Position {}  {x:.4} / {y:.4}", ["X", "Y", "Z"][i]));
                    }
                }
            }
            (None, None) => {}
            _ => return Some("Position component mismatch".into()),
        }
        fn compare<T: PartialEq + std::fmt::Display, const N: usize>(
            a: Option<[T; N]>,
            b: Option<[T; N]>,
            names: [&str; N],
        ) -> Option<String> {
            match (a, b) {
                (Some(a), Some(b)) => a
                    .into_iter()
                    .zip(b)
                    .zip(names)
                    .find(|((x, y), _)| x != y)
                    .map(|((x, y), field)| format!("{field}  {x} / {y}")),
                (None, None) => None,
                _ => Some(format!("{} Component mismatch", names[0])),
            }
        }
        compare(
            self.stats,
            other.stats,
            [
                "Health",
                "Mana",
                "Shield",
                "Shield remaining",
                "Cooldown",
                "Cast",
            ],
        )
        .or_else(|| {
            compare(
                self.transform,
                other.transform,
                ["Yaw", "Pitch", "Roll", "Scale"],
            )
        })
        .or_else(|| {
            compare(
                self.animation,
                other.animation,
                ["Animation node", "Animation frame"],
            )
        })
    }
}
#[derive(Default)]
struct Seat {
    actor: Option<u32>,
    pending: std::collections::VecDeque<Sequenced>,
    confirmed: u64,
    sync: bool,
    last_sync: u64,
    rewind: bool,
}
fn security(addr: SocketAddr, tls: Option<&Path>) -> io::Result<Option<Identity>> {
    if !addr.ip().is_loopback() && tls.is_none() {
        return Err(invalid("Remote testing requires --tls-dir mutual TLS"));
    }
    tls.map(Identity::load).transpose()
}
fn open(root: &Path, profile: &GameProfile) -> io::Result<Editor> {
    let e = Editor::project_levels(root, profile.clone(), false)?;
    let map = e.doc.current();
    e.inspector.validate(map)?;
    crate::desktop::workbench::motion::validate(map, &e.assets)?;
    Ok(e)
}

struct Window {
    base: Vec<u8>,
    steps: Vec<Vec<Input>>,
}
impl Window {
    fn packet(&self, now: u64, snapshot: &[u8]) -> io::Result<Option<Vec<u8>>> {
        if self.steps.is_empty() || self.steps.len() > WARMUP {
            return Ok(None);
        }
        let journal = serde_json::to_vec(&self.steps)?;
        if journal.len() > 128 * 1024 || self.base.len() + journal.len() + 56 > MAX_FRAME_BYTES {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        bytes.extend(now.to_le_bytes());
        bytes.extend(SceneSave::decode(snapshot)?.state_digest()?);
        bytes.extend((self.base.len() as u32).to_le_bytes());
        bytes.extend(&self.base);
        bytes.extend(journal);
        Ok(Some(bytes))
    }
}
pub struct PlayServer {
    window: Option<Window>,
    physics_origin: Option<Window>,
    listener: Listener,
    seats: BTreeMap<NetId, Seat>,
    session: Session,
    source: xrack_game::map::WorldMap,
    actors: Vec<u32>,
}
impl PlayServer {
    pub async fn bind(root: &Path, addr: SocketAddr, tls: Option<&Path>) -> io::Result<Self> {
        Self::bind_with_profile(root, addr, tls, &GameProfile::new()?).await
    }
    pub async fn bind_with_profile(
        root: &Path,
        addr: SocketAddr,
        tls: Option<&Path>,
        profile: &GameProfile,
    ) -> io::Result<Self> {
        let credentials = security(addr, tls)?;
        let editor = open(root, profile)?;
        let source = editor.doc.current().clone();
        let actors: Vec<_> = source
            .objects
            .iter()
            .filter(|p| {
                p.kind == "spawn"
                    && source.scene.parent_id(p.id).is_none()
                    && !crate::desktop::play::read::<crate::desktop::play::Motion>(
                        &source, p.id, "Motion",
                    )
                    .is_some_and(|m| m.gravity)
            })
            .map(|p| p.id)
            .collect();
        if actors.is_empty() {
            return Err(invalid("Multiplayer needs a root with gravity off spawn"));
        }
        let session = editor
            .inspector
            .profile()
            .start(&source, Default::default())?;
        let physical = source.objects.iter().any(|p| {
            crate::desktop::play::collider(&source, p.id).is_some()
                || source
                    .scene
                    .components(p.id)
                    .is_some_and(|c| c.contains_key("CharacterMotor") || c.contains_key("Vehicle"))
        });
        let physics_origin = if physical {
            Some(Window {
                base: session.checkpoint(&source)?.encode()?,
                steps: vec![],
            })
        } else {
            None
        };
        let mut listener = Listener::bind(addr, 16, 256).await?;
        if let Some(identity) = credentials {
            listener.require_tls(identity)?;
        }
        Ok(Self {
            window: None,
            physics_origin,
            listener,
            session,
            source,
            seats: BTreeMap::new(),
            actors,
        })
    }
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.listener.address()
    }
    pub fn step(&mut self) -> io::Result<()> {
        let now = self.session.runtime.app.time().tick;
        for event in self.listener.poll()? {
            match event {
                Event::Join(id) => {
                    let actor = self
                        .actors
                        .iter()
                        .copied()
                        .find(|a| !self.seats.values().any(|s| s.actor == Some(*a)));
                    self.seats.insert(
                        id,
                        Seat {
                            actor,
                            sync: true,
                            ..Default::default()
                        },
                    );
                }
                Event::Leave(id) => {
                    self.seats.remove(&id);
                }
                Event::Message(id, p) => {
                    let Some(seat) = self.seats.get_mut(&id) else {
                        continue;
                    };
                    match p.kind {
                        PROBE if p.bytes.len() == 8 => self.listener.send(id, ECHO, &p.bytes),
                        INPUT if seat.actor.is_some() => {
                            let next = seat.confirmed.saturating_add(1 + seat.pending.len() as u64);
                            if let Ok(cmd) = serde_json::from_slice::<Sequenced>(&p.bytes)
                                && cmd.serial == next
                                && seat.pending.len() < MAX_INPUTS
                            {
                                seat.pending.push_back(cmd);
                            } else {
                                self.listener.close(id);
                            }
                        }
                        REWIND | RESYNC if p.bytes.is_empty() => {
                            seat.sync = true;
                            seat.rewind = p.kind == REWIND;
                        }
                        _ => self.listener.close(id),
                    }
                }
            }
        }
        let mut snapshot = None;
        if self
            .seats
            .values()
            .any(|s| s.sync && (s.last_sync == 0 || now.saturating_sub(s.last_sync) >= 25))
        {
            let bytes = self.session.checkpoint(&self.source)?.encode()?;
            if bytes.len() + 12 > MAX_FRAME_BYTES {
                return Err(invalid("Snapshot exceeds transport limit"));
            }
            snapshot = Some(bytes);
        }
        // Serialize at most once per window. Retain no history in empty rooms.
        let replay = if let (Some(old), Some(bytes)) = (
            self.physics_origin.as_ref().or(self.window.as_ref()),
            &snapshot,
        ) && self.seats.values().any(|s| s.rewind)
        {
            old.packet(now, bytes)?
        } else {
            None
        };
        if self.seats.is_empty() {
            self.window = None;
        } else if self.window.as_ref().is_none_or(|w| w.steps.len() >= WINDOW) {
            let bytes = match &snapshot {
                Some(bytes) => bytes.clone(),
                None => self.session.checkpoint(&self.source)?.encode()?,
            };
            self.window = Some(Window {
                base: bytes,
                steps: Vec::with_capacity(WINDOW),
            });
        }
        let mut commands = Vec::new();
        for (&id, s) in &mut self.seats {
            if s.sync
                && (s.last_sync == 0 || now.saturating_sub(s.last_sync) >= 25)
                && let Some(bytes) = &snapshot
            {
                let mut payload = s.actor.unwrap_or_default().to_le_bytes().to_vec();
                payload.extend_from_slice(&s.confirmed.to_le_bytes());
                if let Some(history) = replay.as_ref().filter(|_| s.rewind) {
                    payload.extend_from_slice(history);
                    self.listener.send(id, REPLAY, &payload);
                } else {
                    payload.extend_from_slice(bytes);
                    self.listener.send(id, SNAPSHOT, &payload);
                }
                s.rewind = false;
                s.last_sync = now;
                s.sync = false;
            }
            if let Some(Sequenced { serial, command }) = s.pending.pop_front() {
                s.confirmed = serial;
                let input = Input {
                    actor: s.actor,
                    command,
                };
                match input.apply(&mut self.session, &self.source) {
                    Ok(()) => commands.push(input),
                    Err(e) => self.listener.send(id, REJECT, e.to_string().as_bytes()),
                }
            }
        }
        self.session.step().map_err(io::Error::other)?;
        if let Some(origin) = &mut self.physics_origin {
            if origin.steps.len() < WARMUP {
                origin.steps.push(commands.clone());
            } else {
                self.physics_origin = None;
            }
        }
        if let Some(window) = &mut self.window {
            window.steps.push(commands.clone());
        }
        if !self.seats.is_empty() {
            let mut ids = self
                .seats
                .values()
                .filter_map(|s| s.actor)
                .collect::<std::collections::BTreeSet<_>>();
            let objects = &self.source.objects;
            let start = (now as usize).wrapping_mul(AUDIT_WIDTH) % objects.len().max(1);
            ids.extend(
                objects
                    .iter()
                    .cycle()
                    .skip(start)
                    .take(AUDIT_WIDTH.min(objects.len()))
                    .map(|o| o.id),
            );
            let tick = Tick {
                acknowledgements: self
                    .seats
                    .values()
                    .filter_map(|s| s.actor.map(|key| (key, s.confirmed)))
                    .collect(),
                number: self.session.runtime.app.time().tick,
                commands,
                peers: self.seats.len(),
                players: ids
                    .into_iter()
                    .map(|id| ActorSample::capture(&self.session, id))
                    .collect(),
            };
            let bytes = serde_json::to_vec(&tick)?;
            for &id in self.seats.keys() {
                self.listener.send(id, STEP, &bytes);
            }
        }
        Ok(())
    }
    pub async fn run(mut self) -> io::Result<()> {
        let mut clock = tokio::time::interval(PERIOD);
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            clock.tick().await;
            self.step()?;
        }
    }
}

#[derive(Default)]
struct Diagnostics {
    next_probe: u64,
    probe: Option<(u64, std::time::Instant)>,
    timings: std::collections::VecDeque<f64>,
    bytes: u64,
    compared: u64,
    last_difference: String,
    samples: std::collections::VecDeque<(u64, u64, u64, usize, u32)>,
}
impl Diagnostics {
    fn summary(&self) -> String {
        let mut latency = self.timings.iter().copied().collect::<Vec<_>>();
        latency.sort_by(f64::total_cmp);
        let p95 = latency
            .get((latency.len() * 95).div_ceil(100).saturating_sub(1))
            .copied()
            .unwrap_or_default();
        let jitter = self
            .timings
            .iter()
            .zip(self.timings.iter().skip(1))
            .map(|(a, b)| (a - b).abs())
            .sum::<f64>()
            .abs()
            / self.timings.len().saturating_sub(1).max(1) as f64;
        let current = self
            .timings
            .back()
            .map_or_else(|| "Sampling".to_owned(), |n| format!("{n:.1} ms"));
        format!(
            "RTT  {current}     P95  {p95:.1} ms\nJitter  {jitter:.1} ms     Samples  {}\nReceived  {} KiB     Checks  {}\n{}",
            latency.len(),
            self.bytes / 1024,
            self.compared,
            if self.last_difference.is_empty() {
                "Sampled fields match"
            } else {
                &self.last_difference
            }
        )
    }
    fn export(&self, dir: &Path) -> io::Result<String> {
        use std::io::Write;
        let mut f = tempfile::Builder::new()
            .prefix("remote-")
            .suffix(".csv")
            .tempfile_in(dir)?;
        writeln!(f, "frame,rtt_us,rx_bytes,checked_actors,mismatch_actor")?;
        for (n, rtt, bytes, count, actor) in &self.samples {
            writeln!(f, "{n},{rtt},{bytes},{count},{actor}")?;
        }
        let (_, path) = f.keep().map_err(|e| e.error)?;
        Ok(path.display().to_string())
    }
}
pub struct PlayClient {
    verified: Option<ReplayTape>,
    rolled: u64,
    replay_frames: usize,
    rejected_replay: u64,
    prediction: Prediction,
    stats: Diagnostics,
    channel: Channel,
    actor: u32,
    peers: usize,
    tick: u64,
    last: std::time::Instant,
    syncing: bool,
    corrections: usize,
    rejected: Option<String>,
}
impl PlayClient {
    fn rollback(&mut self, editor: &mut Editor, payload: &[u8]) -> io::Result<()> {
        fn take<const N: usize>(b: &mut &[u8]) -> io::Result<[u8; N]> {
            let Some((v, rest)) = b.split_first_chunk::<N>() else {
                return Err(invalid("Incomplete rollback header"));
            };
            *b = rest;
            Ok(*v)
        }
        let mut bytes = payload;
        let actor = u32::from_le_bytes(take(&mut bytes)?);
        let ack = u64::from_le_bytes(take(&mut bytes)?);
        let current = u64::from_le_bytes(take(&mut bytes)?);
        let expected = take::<32>(&mut bytes)?;
        let size = u32::from_le_bytes(take(&mut bytes)?) as usize;
        if actor != self.actor
            || current < self.tick
            || size > bytes.len()
            || bytes.len() - size > 128 * 1024
        {
            return Err(invalid("Invalid rollback window"));
        }
        let (base, journal) = bytes.split_at(size);
        let steps: Vec<Vec<Input>> = serde_json::from_slice(journal)?;
        let mut tape = ReplayTape {
            format: 1,
            base: SceneSave::decode(base)?,
            steps,
            checks: vec![],
        };
        let (candidate, checks) = tape.replay(editor, false)?;
        if candidate.runtime.app.time().tick != current || checks.last() != Some(&expected) {
            return Err(invalid("Replay time or digest mismatch"));
        }
        tape.checks = checks;
        self.prediction.confirm(ack)?;
        self.tick = current;
        self.rolled += 1;
        self.replay_frames = tape.steps.len();
        self.verified = Some(tape);
        self.last = std::time::Instant::now();
        editor.predicted = None;
        editor.session = Some(candidate);
        editor.mix_grids = Default::default();
        editor.foot_locks.clear();
        self.syncing = false;
        Ok(())
    }
    fn restore(&mut self, editor: &mut Editor, bytes: &[u8]) -> io::Result<()> {
        let (id, data) = bytes
            .split_first_chunk::<4>()
            .ok_or_else(|| invalid("Incomplete session snapshot"))?;
        let (confirmed, data) = data
            .split_first_chunk::<8>()
            .ok_or_else(|| invalid("Snapshot missing input sequence"))?;

        let save = SceneSave::decode(data)?;
        let session =
            editor
                .inspector
                .profile()
                .restore(editor.doc.current(), &save, Default::default())?;
        self.prediction.confirm(u64::from_le_bytes(*confirmed))?;
        editor.predicted = None;
        editor.mix_grids = Default::default();
        editor.foot_locks.clear();
        self.stats.bytes += bytes.len() as u64 + 5;
        self.actor = u32::from_le_bytes(*id);
        self.tick = session.runtime.app.time().tick;
        editor.session = Some(session);
        self.syncing = false;
        self.last = std::time::Instant::now();
        Ok(())
    }
    fn send(&mut self, input: Request) -> io::Result<()> {
        if self.actor == 0 {
            return Err(invalid(
                "Spectating. Add a root spawn to enable another player.",
            ));
        }
        if self.syncing || self.prediction.pending.len() >= MAX_INPUTS {
            return Err(invalid("Waiting for server acknowledgment"));
        }
        let next = Sequenced {
            serial: self
                .prediction
                .sent
                .checked_add(1)
                .ok_or_else(|| invalid("Input sequence exhausted"))?,
            command: input,
        };
        self.channel.send(INPUT, &serde_json::to_vec(&next)?)?;
        self.prediction.sent = next.serial;
        self.prediction
            .pending
            .push_back((self.prediction.local_step, next));
        Ok(())
    }
    fn poll(&mut self, e: &mut Editor) -> io::Result<()> {
        if self.stats.probe.is_none() && self.tick >= self.stats.next_probe {
            self.stats.next_probe = self.tick.saturating_add(10);
            self.channel.send(PROBE, &self.tick.to_le_bytes())?;
            self.stats.probe = Some((self.tick, std::time::Instant::now()));
        }
        self.channel.flush()?;
        for _ in 0..12 {
            let Some(packet) = self.channel.receive()? else {
                break;
            };
            if packet.kind != SNAPSHOT {
                self.stats.bytes += packet.bytes.len() as u64 + 5;
            }
            match packet.kind {
                ECHO => {
                    if let Some((token, time)) = self.stats.probe
                        && token.to_le_bytes() == packet.bytes.as_slice()
                    {
                        self.stats.probe = None;
                        if self.stats.timings.len() >= 120 {
                            self.stats.timings.pop_front();
                        }
                        self.stats
                            .timings
                            .push_back(time.elapsed().as_secs_f64() * 1000.);
                    }
                }
                REPLAY if self.syncing => {
                    if let Err(err) = self.rollback(e, &packet.bytes) {
                        self.rejected_replay += 1;
                        self.stats.last_difference = format!("{err} · Full snapshot requested");
                        self.channel.send(RESYNC, &[])?;
                    } else {
                        self.corrections += 1;
                    }
                }
                SNAPSHOT => {
                    self.restore(e, &packet.bytes)?;
                    self.corrections += 1;
                }
                REJECT => self.rejected = Some(String::from_utf8_lossy(&packet.bytes).into_owned()),
                STEP if !self.syncing => {
                    let frame: Tick = serde_json::from_slice(&packet.bytes)?;
                    let s = e
                        .session
                        .as_mut()
                        .ok_or_else(|| invalid("Multiplayer session lost"))?;
                    if frame.number != self.tick + 1 {
                        return Err(invalid("Discontinuous simulation ticks, Reconnect"));
                    }
                    if self.actor != 0 {
                        let ack = frame
                            .acknowledgements
                            .iter()
                            .find(|(key, _)| *key == self.actor)
                            .ok_or_else(|| invalid("Player left"))?;
                        self.prediction.confirm(ack.1)?;
                    }
                    for input in frame.commands {
                        input.apply(s, e.doc.current())?;
                    }
                    s.step().map_err(io::Error::other)?;
                    self.tick = frame.number;
                    self.peers = frame.peers;
                    self.last = std::time::Instant::now();
                    let mut error = 0;
                    let mut checked = 0;
                    for actor in &frame.players {
                        checked += 1;
                        if let Some(diff) = actor.difference(s) {
                            error = actor.id;
                            self.stats.last_difference =
                                format!("Frame {}   #{}   {diff}", self.tick, error);
                            break;
                        }
                    }
                    self.stats.compared += checked as u64;
                    if self.stats.samples.len() >= 1500 {
                        self.stats.samples.pop_front();
                    }
                    let rtt = self
                        .stats
                        .timings
                        .back()
                        .map_or(0, |n| (n * 1000.).round() as u64);
                    self.stats.samples.push_back((
                        self.tick,
                        rtt,
                        self.stats.bytes,
                        checked,
                        error,
                    ));
                    if error != 0 {
                        self.channel.send(REWIND, &[])?;
                        self.syncing = true;
                    }
                }
                STEP => {}
                _ => return Err(invalid("Unknown multiplayer protocol")),
            }
        }
        if self.last.elapsed() > TIMEOUT {
            return Err(invalid("Connection timed out, Reconnect"));
        }
        Ok(())
    }
    fn label(&self) -> String {
        let role = if self.actor == 0 {
            "Spectate".into()
        } else {
            format!("#{}   Click to move   Q Cast", self.actor)
        };
        format!(
            "Online  {} players    Frame {}   {}    Corrections {}",
            self.peers, self.tick, role, self.corrections
        )
    }
    pub(crate) fn event(
        &mut self,
        e: &mut Editor,
        ui: &mut Studio,
        verb: &str,
        point: [f64; 2],
    ) -> io::Result<()> {
        let mut updated = false;
        match verb {
            "remote-predict" => self.prediction.disabled = !self.prediction.disabled,
            "canvas" => {
                let [x, z] = e
                    .camera
                    .intersect_plane(point, 0.)
                    .ok_or_else(|| invalid("Click the ground"))?;
                self.send(Request::Move([
                    (360. + x * 20.).round() as i16,
                    (240. + z * 20.).round() as i16,
                ]))?;
            }
            "remote-tape" => {
                let tape = self
                    .verified
                    .as_ref()
                    .ok_or_else(|| invalid("Verify a rollback first"))?;
                let path = e
                    .file
                    .path()
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join(format!("verified-{}-{}.xrreplay", self.actor, self.tick));
                tape.write(&path)?;
                ui.set_remote_report(path.display().to_string());
            }
            "remote-export" => {
                let dir = e.file.path().parent().unwrap_or(Path::new("."));
                ui.set_remote_report(self.stats.export(dir)?);
            }
            "remote-rollback" if !self.syncing => {
                self.verified = None;
                self.channel.send(REWIND, &[])?;
                self.syncing = true;
            }
            "remote-rollback" => {}
            "remote-sync" if !self.syncing => {
                self.channel.send(RESYNC, &[])?;
                self.syncing = true;
            }
            "remote-sync" => {}
            "cast" => self.send(Request::Cast)?,
            "tick" => {
                let before = self.tick;
                self.prediction.local_step = self.prediction.local_step.saturating_add(1);
                self.poll(e)?;
                updated = self.tick != before;
            }
            "world-poll" => return Ok(()),
            _ => return Err(invalid("The server controls scene and time")),
        }
        let next = if self.syncing {
            None
        } else {
            e.session
                .as_ref()
                .and_then(|s| self.prediction.replay(s, self.actor))
                .map(|p| (self.actor, p))
        };
        if updated || next != e.predicted {
            e.predicted = next;
            e.draw(ui, true);
        }
        ui.set_verified_rollbacks(self.rolled as i64);
        ui.set_replayed_frames(self.replay_frames as i64);
        ui.set_replay_fallbacks(self.rejected_replay as i64);
        ui.set_prediction_enabled(!self.prediction.disabled);
        ui.set_input_ack(self.prediction.ack as i64);
        ui.set_prediction_steps(self.prediction.replayed as i64);
        ui.set_input_pending(self.prediction.pending.len() as i64);
        if let Some(error) = self.rejected.take() {
            return Err(io::Error::other(error));
        }
        if ui.get_remote_panel() {
            ui.set_remote_stats(self.stats.summary());
        }
        ui.set_remote_info(if self.syncing {
            "Receiving authoritative snapshot".into()
        } else {
            self.label()
        });
        Ok(())
    }
}
async fn connect(
    root: &Path,
    profile: &GameProfile,
    addr: SocketAddr,
    tls: Option<&Path>,
    name: Option<&str>,
) -> io::Result<(Editor, PlayClient)> {
    let credentials = security(addr, tls)?;
    let mut editor = open(root, profile)?;
    editor.preview = true;
    tokio::time::timeout(TIMEOUT, async {
        let channel = match credentials {
            Some(keys) => Channel::connect_tls(addr, keys, name).await?,
            None => Channel::connect(addr).await?,
        };
        let mut client = PlayClient {
            verified: None,
            rolled: 0,
            replay_frames: 0,
            rejected_replay: 0,
            prediction: Prediction::default(),
            stats: Diagnostics::default(),
            channel,
            actor: 0,
            peers: 0,
            tick: 0,
            last: std::time::Instant::now(),
            syncing: false,
            corrections: 0,
            rejected: None,
        };
        loop {
            if let Some(p) = client.channel.receive()? {
                if p.kind != SNAPSHOT {
                    return Err(invalid("Server snapshot required"));
                }
                client.restore(&mut editor, &p.bytes)?;
                return Ok((editor, client));
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    })
    .await
    .map_err(|_| invalid("Connection to host timed out"))?
}
pub async fn join_play(
    root: &Path,
    addr: SocketAddr,
    tls: Option<&Path>,
    name: Option<&str>,
) -> io::Result<(Studio, SceneScope)> {
    join_play_with_profile(root, addr, tls, name, &GameProfile::new()?).await
}
pub async fn join_play_with_profile(
    root: &Path,
    addr: SocketAddr,
    tls: Option<&Path>,
    name: Option<&str>,
    profile: &GameProfile,
) -> io::Result<(Studio, SceneScope)> {
    let (mut editor, client) = connect(root, profile, addr, tls, name).await?;
    let label = client.label();
    editor.remote = Some(client);
    let (mut ui, scope) = crate::desktop::mount(editor, true)?;
    ui.set_player(true);
    ui.set_remote_info(label);
    Ok((ui, scope))
}
pub async fn check_play(
    root: &Path,
    addr: SocketAddr,
    tls: Option<&Path>,
    name: Option<&str>,
    count: u32,
) -> io::Result<String> {
    check_play_recording(root, addr, tls, name, count, None).await
}
/// Verify an actual authoritative window before recording accepted inputs.
pub async fn check_play_recording(
    root: &Path,
    addr: SocketAddr,
    tls: Option<&Path>,
    name: Option<&str>,
    count: u32,
    record: Option<&Path>,
) -> io::Result<String> {
    check_play_with_profile(root, addr, tls, name, count, record, &GameProfile::new()?).await
}
pub async fn check_play_with_profile(
    root: &Path,
    addr: SocketAddr,
    tls: Option<&Path>,
    name: Option<&str>,
    count: u32,
    record: Option<&Path>,
    profile: &GameProfile,
) -> io::Result<String> {
    let (mut editor, mut client) = connect(root, profile, addr, tls, name).await?;
    let end = client.tick + u64::from(count);
    while client.tick < end {
        client.poll(&mut editor)?;
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
    if let Some(path) = record {
        client.channel.send(REWIND, &[])?;
        client.syncing = true;
        tokio::time::timeout(TIMEOUT, async {
            while client.syncing {
                client.poll(&mut editor)?;
                tokio::time::sleep(Duration::from_millis(3)).await;
            }
            let tape = client.verified.as_ref().ok_or_else(|| {
                invalid(&format!(
                    "No verifiable replay received  {}",
                    client.stats.last_difference
                ))
            })?;
            tape.write(path)
        })
        .await
        .map_err(|_| invalid("Replay verification timed out"))??;
    }
    Ok(format!("{}\n{}", client.label(), client.stats.summary()))
}
