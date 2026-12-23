use super::{
    COMMAND, Command, DELTA, FULL, HELLO, Hello, MAX_AGE, MAX_REQUEST_BYTES, PROTOCOL, RESPONSE,
    Request, StateConfig, StateReply, StateStatus, StateTiming, StateTraffic, invalid,
};
use crate::play::{GameProfile, Session, sync::SceneFrame};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    net::SocketAddr,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use xrack_ecs::Entity;
use xrack_game::{
    replication::NetId,
    transport::{Event, Listener},
};

// A stream identifies a timeline, never a credential. A new server must
// not start at the same counter as every old listener. Keep IDs increasing
// within the process even when the wall clock stalls or steps back.
fn new_stream() -> io::Result<u64> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    NEXT.fetch_max(
        u64::try_from(now.as_micros()).map_err(io::Error::other)?,
        Ordering::Relaxed,
    );
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .map_err(|_| invalid("State stream IDs exhausted"))
}
struct Peer {
    owner: Option<u32>,
    stream: u64,
    previous: Option<SceneFrame>,
    sent: VecDeque<u64>,
    full_tick: u64,
    sequence: u64,
    last_edit: Option<u64>,
    held: BTreeMap<u32, (Entity, u64)>,
}
impl Peer {
    fn request(&mut self, session: &mut Session, request: Request) -> StateStatus {
        if request.sequence <= self.sequence {
            return StateStatus::Stale;
        }
        self.sequence = request.sequence;
        let Some(owner) = self.owner else {
            return StateStatus::ReadOnly;
        };
        let now = session.runtime.app.time().tick;
        if !self.sent.contains(&request.tick) || request.tick > now || now - request.tick > MAX_AGE
        {
            return StateStatus::Stale;
        }
        match request.command {
            Command::Edit(edits) => {
                if self.last_edit.is_some_and(|last| request.tick <= last) {
                    return StateStatus::Stale;
                }
                self.last_edit = Some(request.tick);
                if session.apply_peer_fields(owner, &edits).is_err() {
                    return StateStatus::Rejected;
                }
            }
            Command::Input(sample) => {
                let Ok(entity) = session.apply_peer_input(owner, &sample) else {
                    return StateStatus::Rejected;
                };
                if sample.held.is_empty() && sample.stick == [0.; 2] {
                    self.held.remove(&sample.actor);
                } else {
                    self.held.insert(sample.actor, (entity, now));
                }
            }
        }
        StateStatus::Accepted
    }

    fn expire(&mut self, session: &mut Session, timeout: u64) {
        let tick = session.runtime.app.time().tick;
        self.held.retain(|&actor, &mut (entity, last)| {
            if tick.saturating_sub(last) < timeout
                && self
                    .owner
                    .is_some_and(|id| session.peer_input_active(id, actor, entity))
            {
                return true;
            }
            session.release_peer_input(entity);
            false
        });
    }
}

pub struct StateServer {
    channel: Listener,
    session: Session,
    peers: BTreeMap<NetId, Peer>,
    seats: Option<BTreeMap<NetId, Option<u32>>>,
    timing: StateTiming,
    traffic: StateTraffic,
}
impl StateServer {
    /// Start from verified installed content, without opening the editor,
    /// loading a local save or creating a player window.
    pub async fn open_installed(
        root: &Path,
        level: Option<&str>,
        addr: SocketAddr,
        profile: GameProfile,
        config: StateConfig,
    ) -> io::Result<Self> {
        let project = crate::player::PlayerProject::open(root, profile)?;
        let index = match level {
            Some(name) => project.catalog().index_of(name)?,
            None => project.catalog().entry(),
        };
        let session = project.start_authority(index)?;
        Self::bind_with(addr, session, config).await
    }
    pub async fn bind(addr: SocketAddr, session: Session) -> io::Result<Self> {
        Self::bind_with(addr, session, StateConfig::default()).await
    }
    pub async fn bind_with(
        addr: SocketAddr,
        session: Session,
        config: StateConfig,
    ) -> io::Result<Self> {
        config.timing.validate()?;
        if let Some(access) = &config.access {
            let owners = session.network_owners();
            if access
                .seats
                .values()
                .flatten()
                .any(|owner| !owners.contains(owner))
            {
                return Err(invalid(
                    "Account seat is not a stable NetworkSync owner in this scene",
                ));
            }
        } else if !addr.ip().is_loopback() {
            return Err(invalid(
                "Remote state connections require TLS, accounts and seats",
            ));
        }
        let mut channel = Listener::bind(addr, 16, MAX_REQUEST_BYTES).await?;
        let seats = if let Some(access) = config.access {
            channel.require_tls(access.identity)?;
            channel.restrict(access.accounts)?;
            Some(access.seats)
        } else {
            None
        };
        Ok(Self {
            channel,
            session,
            peers: BTreeMap::new(),
            seats,
            timing: config.timing,
            traffic: StateTraffic::default(),
        })
    }
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.channel.address()
    }
    pub fn session(&self) -> &Session {
        &self.session
    }
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }
    pub fn authenticated(&self) -> bool {
        self.channel.authenticated()
    }
    pub fn traffic(&self) -> StateTraffic {
        self.traffic
    }

    fn join(&mut self, id: NetId) -> io::Result<()> {
        let owner = match &self.seats {
            Some(seats) => {
                let Some(&seat) = seats.get(&id) else {
                    self.channel.close(id);
                    return Ok(());
                };
                seat
            }
            None => self
                .session
                .network_owners()
                .into_iter()
                .find(|seat| !self.peers.values().any(|p| p.owner == Some(*seat))),
        };
        let stream = new_stream()?;
        let hello = Hello {
            protocol: PROTOCOL,
            owner,
            stream,
            timing: self.timing,
        };
        self.channel.send(id, HELLO, &serde_json::to_vec(&hello)?);
        self.peers.insert(
            id,
            Peer {
                owner,
                stream,
                previous: None,
                sent: VecDeque::new(),
                full_tick: 0,
                sequence: 0,
                last_edit: None,
                held: BTreeMap::new(),
            },
        );
        Ok(())
    }
    fn leave(&mut self, id: NetId) {
        if let Some(mut peer) = self.peers.remove(&id) {
            peer.expire(&mut self.session, 0);
        }
    }

    pub fn step(&mut self) -> io::Result<()> {
        for event in self.channel.poll()? {
            match event {
                Event::Join(net) => self.join(net)?,
                Event::Leave(net) => self.leave(net),
                Event::Message(net, packet) => {
                    let Some(peer) = self.peers.get_mut(&net) else {
                        continue;
                    };
                    let Ok(request) = serde_json::from_slice::<Request>(&packet.bytes) else {
                        self.channel.close(net);
                        self.leave(net);
                        continue;
                    };
                    if packet.kind != COMMAND || request.sequence == 0 {
                        self.channel.close(net);
                        self.leave(net);
                        continue;
                    }
                    let response = StateReply {
                        sequence: request.sequence,
                        tick: request.tick,
                        boundary: self.session.runtime.app.time().tick,
                        status: peer.request(&mut self.session, request),
                    };
                    if response.status == StateStatus::Accepted {
                        self.traffic.accepted += 1;
                    } else {
                        self.traffic.refused += 1;
                    }
                    self.channel
                        .send(net, RESPONSE, &serde_json::to_vec(&response)?);
                }
            }
        }
        for peer in self.peers.values_mut() {
            peer.expire(&mut self.session, self.timing.input_timeout);
        }
        self.session.step().map_err(io::Error::other)?;
        let tick = self.session.runtime.app.time().tick;
        for (&net, peer) in &mut self.peers {
            let full = peer.previous.is_none()
                || tick.saturating_sub(peer.full_tick) >= self.timing.full_ticks;
            if !full
                && peer
                    .previous
                    .as_ref()
                    .is_some_and(|last| tick.saturating_sub(last.tick()) < self.timing.delta_ticks)
            {
                continue;
            }
            let next = self.session.project_state(peer.stream, peer.owner)?;
            let mut bytes = Vec::new();
            next.write_to(&mut bytes, if full { None } else { peer.previous.as_ref() })?;
            self.traffic.state_bytes += bytes.len() as u64;
            if full {
                peer.full_tick = tick;
                self.traffic.full += 1;
            } else {
                self.traffic.delta += 1;
            }
            self.channel
                .send(net, if full { FULL } else { DELTA }, &bytes);
            while peer
                .sent
                .front()
                .is_some_and(|&t| tick.saturating_sub(t) > MAX_AGE)
            {
                peer.sent.pop_front();
            }
            peer.sent.push_back(tick);
            peer.previous = Some(next);
        }
        Ok(())
    }
}
