//! Tick-driven TCP replication. Each connection receives a fresh full
//! baseline followed by ordered deltas. A broken stream is never resumed.
mod failover;
mod handoff;
mod prediction;
use super::*;
use crate::transport::{Channel, Event, Listener, invalid};
pub use failover::{FailoverClient, RoomRegion, RoomRoutes, RoomUpdate};
pub use handoff::{Coordinator, Replica, ReplicaStatus};
pub use prediction::{PredictionStats, PredictiveClient};
use serde::{Serialize, de::DeserializeOwned};
use std::{net::SocketAddr, sync::Arc};
const HELLO: u8 = 1;
const COMMAND: u8 = 2;
const FULL: u8 = 3;
const DELTA: u8 = 4;
const REFUSED: u8 = 5;
const MAX_INPUT: usize = 16384;
const MAGIC: u32 = 0x58524701;
/// Square interest regions in authoritative simulation coordinates.
/// New rows enter at radius, existing rows stay through retain.
#[derive(Clone, Copy)]
pub struct Regions {
    pub edge: i64,
    pub radius: u32,
    pub retain: u32,
    pub position: fn(&World, Entity) -> Option<[i64; 2]>,
}
impl Regions {
    fn cell(self, pos: [i64; 2]) -> [i64; 2] {
        pos.map(|n| n.div_euclid(self.edge))
    }
}
type Member = (Entity, NetId);
/// Index each network root once per tick. Children migrate with the root,
/// preserving the parent invariant of StateFrame when crossing an edge.
struct RegionIndex {
    rows: BTreeMap<i64, BTreeMap<i64, Vec<Member>>>,
    global: Vec<Member>,
    centers: BTreeMap<NetId, [i64; 2]>,
    policy: Regions,
}
impl RegionIndex {
    fn build(world: &World, policy: Regions) -> io::Result<Self> {
        let mut index = Self {
            rows: Default::default(),
            global: vec![],
            centers: Default::default(),
            policy,
        };
        let mut ids = BTreeSet::new();
        let mut roots = BTreeMap::new();
        for (entity, &id) in world.query::<NetId>() {
            if !ids.insert(id) {
                return Err(invalid("duplicate network ID"));
            }
            let mut root = entity;
            while let Some(parent) = world.parent(root) {
                root = parent;
            }
            let position = roots
                .entry(root)
                .or_insert_with(|| (policy.position)(world, root).map(|p| policy.cell(p)));
            if let Some([x, z]) = *position {
                index.centers.insert(id, [x, z]);
                index
                    .rows
                    .entry(x)
                    .or_default()
                    .entry(z)
                    .or_default()
                    .push((entity, id));
            } else {
                index.global.push((entity, id));
            }
        }
        Ok(index)
    }
    fn select<T>(&self, peer: NetId, prev: Option<&StateFrame<T>>) -> Vec<Member> {
        let [cx, cz] = self.centers.get(&peer).copied().unwrap_or_default();
        let r = i64::from(self.policy.retain);
        let mut selected = self.global.clone();
        for (&x, zs) in self.rows.range(cx.saturating_sub(r)..=cx.saturating_add(r)) {
            for (&z, cell) in zs.range(cz.saturating_sub(r)..=cz.saturating_add(r)) {
                let near = x.abs_diff(cx).max(z.abs_diff(cz)) <= u64::from(self.policy.radius);
                selected.extend(
                    cell.iter().copied().filter(|(_, id)| {
                        near || prev.is_some_and(|frame| frame.get(*id).is_some())
                    }),
                );
            }
        }
        selected.sort_unstable_by_key(|v| v.1);
        selected
    }
}
/// Snapshot work for the last successful authoritative tick. Byte counts
/// exclude the channel header and transport encryption.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReplicationStats {
    pub tick: u64,
    pub full: usize,
    pub deltas: usize,
    pub captures: usize,
    pub encodes: usize,
    pub payload_bytes: u64,
    pub queued_bytes: usize,
}

pub struct Room<I, S, H = ()> {
    handoff: Option<Box<dyn handoff::Handoff>>,
    failed: bool,
    suspended: BTreeMap<NetId, u64>,
    resume_ticks: u64,
    regions: Option<Regions>,
    sockets: Listener,
    server: AuthoritativeServer<I, H>,
    previous: BTreeMap<NetId, Arc<StateFrame<S>>>,
    stats: ReplicationStats,
}
impl<I: DeserializeOwned + Send + Sync + 'static, S: Serialize + PartialEq, H: GameHost>
    Room<I, S, H>
{
    pub async fn bind(
        addr: SocketAddr,
        limit: usize,
        server: AuthoritativeServer<I, H>,
    ) -> io::Result<Self> {
        Ok(Self {
            sockets: Listener::bind(addr, limit, MAX_INPUT).await?,
            server,
            previous: Default::default(),
            stats: Default::default(),
            handoff: None,
            failed: false,
            suspended: Default::default(),
            resume_ticks: 0,
            regions: None,
        })
    }
    pub fn require_tls(mut self, identity: crate::transport::Identity) -> io::Result<Self> {
        self.sockets.require_tls(identity)?;
        Ok(self)
    }
    /// Retain a disconnected player's authoritative entity for a bounded
    /// interval. A subsequent TLS connection must match the very same account.
    pub fn restrict(
        mut self,
        accounts: crate::transport::Accounts,
        resume_ticks: u64,
    ) -> io::Result<Self> {
        if self.handoff.is_some() {
            return Err(invalid("set accounts before enabling handoff"));
        }
        self.sockets.restrict(accounts)?;
        self.resume_ticks = resume_ticks;
        Ok(self)
    }
    /// Persist a serialized player component before replicating each changed
    /// state. A disconnected player immediately releases ownership. Membership
    /// must spawn one T with the authenticated NetId. All participating rooms
    /// must share the account table, component schema and local directory.
    pub fn handoff<T>(mut self, dir: &std::path::Path) -> io::Result<Self>
    where
        T: xrack_ecs::Component + Clone + PartialEq + Serialize + DeserializeOwned,
    {
        if !self.sockets.authenticated()
            || self.tick() != 0
            || self.handoff.is_some()
            || std::any::TypeId::of::<T>() == std::any::TypeId::of::<NetId>()
        {
            return Err(invalid(
                "enable player handoff after TLS accounts and before ticking",
            ));
        }
        self.handoff = Some(Box::new(handoff::Directory::<T>::open(dir)?));
        self.resume_ticks = 0;
        Ok(self)
    }
    /// Use a dedicated, mutually authenticated checkpoint service. Each room
    /// requires a distinct room certificate and a multi-thread Tokio runtime.
    pub async fn remote_handoff<T>(
        mut self,
        address: SocketAddr,
        identity: crate::transport::Identity,
        server_name: Option<&str>,
    ) -> io::Result<Self>
    where
        T: xrack_ecs::Component + Clone + PartialEq + Serialize + DeserializeOwned,
    {
        if !self.sockets.authenticated()
            || self.tick() != 0
            || self.handoff.is_some()
            || std::any::TypeId::of::<T>() == std::any::TypeId::of::<NetId>()
        {
            return Err(invalid(
                "enable remote handoff after TLS accounts and before ticking",
            ));
        }
        self.handoff = Some(Box::new(
            handoff::Remote::<T>::connect(address, identity, server_name).await?,
        ));
        self.resume_ticks = 0;
        Ok(self)
    }
    /// Require a majority of three independent mTLS checkpoint members.
    /// Endpoints must be in ordinal order. A quorum failure ends this room.
    pub async fn replicated_handoff<T>(
        mut self,
        cluster: u64,
        endpoints: [SocketAddr; 3],
        identity: crate::transport::Identity,
        server_name: Option<&str>,
    ) -> io::Result<Self>
    where
        T: xrack_ecs::Component + Clone + PartialEq + Serialize + DeserializeOwned,
    {
        if !self.sockets.authenticated()
            || self.tick() != 0
            || self.handoff.is_some()
            || std::any::TypeId::of::<T>() == std::any::TypeId::of::<NetId>()
        {
            return Err(invalid(
                "enable replication after TLS accounts and before ticking",
            ));
        }
        self.handoff = Some(Box::new(
            handoff::Cluster::<T>::connect(cluster, endpoints, identity, server_name).await?,
        ));
        self.resume_ticks = 0;
        Ok(self)
    }
    pub fn regions(mut self, regions: Regions) -> io::Result<Self> {
        if regions.edge <= 0 || regions.radius > regions.retain {
            return Err(invalid("invalid region window"));
        }
        self.regions = Some(regions);
        Ok(self)
    }
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.sockets.address()
    }
    pub fn replica_status(&self) -> Option<ReplicaStatus> {
        self.handoff.as_ref()?.replica_status()
    }
    pub fn peers(&self) -> usize {
        self.sockets.peers().len()
    }
    pub fn tick(&self) -> u64 {
        self.server.tick()
    }
    /// Called exactly once by the fixed-step host. join/leave controls
    /// entity ownership, accept checks input and project filters each peer.
    pub fn step(
        &mut self,
        membership: impl FnMut(&mut World, NetId, bool),
        accept: impl FnMut(&World, NetId, &I) -> bool,
        project: impl FnMut(&World, NetId, Entity) -> Option<S>,
    ) -> io::Result<()> {
        self.advance(membership, accept, project, false)
    }

    /// Use only for state visible to every participant. View-dependent
    /// projections use step(). Region filters always run per recipient.
    pub fn step_broadcast(
        &mut self,
        membership: impl FnMut(&mut World, NetId, bool),
        accept: impl FnMut(&World, NetId, &I) -> bool,
        mut project: impl FnMut(&World, Entity) -> Option<S>,
    ) -> io::Result<()> {
        self.advance(membership, accept, |w, _, e| project(w, e), true)
    }
    /// Progress writes between ticks, including a newly accepted socket that
    /// was not yet writable. Membership changes are delivered on the next tick.
    pub fn flush_outbound(&mut self) {
        self.sockets.flush_clients();
    }
    pub fn replication_stats(&self) -> ReplicationStats {
        self.stats
    }

    fn advance(
        &mut self,
        mut membership: impl FnMut(&mut World, NetId, bool),
        mut accept: impl FnMut(&World, NetId, &I) -> bool,
        mut project: impl FnMut(&World, NetId, Entity) -> Option<S>,
        broadcast: bool,
    ) -> io::Result<()> {
        if self.failed {
            return Err(invalid("room stopped after an incomplete tick"));
        }
        // A failed step can already have changed membership or simulation data.
        // Do not allow a later tick to publish that partially committed state.
        self.failed = true;
        let now = self.tick();
        self.suspended.retain(|&id, expiry| {
            if *expiry <= now {
                membership(&mut self.server.app.world, id, false);
                false
            } else {
                true
            }
        });
        for event in self.sockets.poll()? {
            match event {
                Event::Join(peer) => {
                    if self.sockets.can_play(peer)
                        && let Some(store) = &mut self.handoff
                    {
                        match store.acquire(peer) {
                            Ok(true) => {}
                            result => {
                                if let Err(e) = result {
                                    eprintln!("Player {} handoff failed {e}", peer.0);
                                }
                                self.sockets.close(peer);
                                continue;
                            }
                        }
                    }
                    if !self.server.join(peer) {
                        return Err(invalid("peer ID already registered"));
                    }
                    if self.sockets.can_play(peer) && self.suspended.remove(&peer).is_none() {
                        membership(&mut self.server.app.world, peer, true);
                        if let Some(store) = &self.handoff {
                            store.restore(&mut self.server.app.world, peer)?;
                        }
                    }
                    let hello = (
                        MAGIC,
                        peer,
                        self.server.stream,
                        self.tick(),
                        self.server.horizon,
                    );
                    self.sockets.send(peer, HELLO, &serde_json::to_vec(&hello)?);
                }
                Event::Leave(peer) => {
                    // Disconnects from a refused ownership request never
                    // retire an entity owned by a different room.
                    if !self.server.leave(peer) {
                        continue;
                    }
                    self.previous.remove(&peer);
                    if self.sockets.can_play(peer) {
                        if self.resume_ticks > 0 {
                            self.suspended
                                .insert(peer, now.saturating_add(self.resume_ticks));
                        } else {
                            membership(&mut self.server.app.world, peer, false);
                            if let Some(store) = &mut self.handoff {
                                store.release(peer)?;
                            }
                        }
                    }
                }
                Event::Message(peer, msg) => {
                    if msg.kind != COMMAND {
                        self.sockets.close(peer);
                        continue;
                    }
                    let Ok((stream, tick, command)) =
                        serde_json::from_slice::<(u64, u64, I)>(&msg.bytes)
                    else {
                        self.sockets.close(peer);
                        continue;
                    };
                    let reason = if !self.sockets.can_play(peer) {
                        Some("read-only account".to_owned())
                    } else if !accept(&self.server.app.world, peer, &command) {
                        Some("invalid input".to_owned())
                    } else {
                        self.server
                            .submit(peer, stream, tick, command)
                            .err()
                            .map(|e| format!("{e:?}"))
                    };
                    if let Some(reason) = reason {
                        self.sockets
                            .send(peer, REFUSED, &serde_json::to_vec(&(tick, reason))?);
                    }
                }
            }
        }
        self.server.step().map_err(io::Error::other)?;
        let world = &self.server.app.world;
        if let Some(store) = &mut self.handoff {
            store.checkpoint(world)?;
        }
        let index = self
            .regions
            .map(|p| RegionIndex::build(world, p))
            .transpose()?;
        let mut stats = ReplicationStats {
            tick: self.tick(),
            ..Default::default()
        };
        let peers = self.sockets.peers();
        let shared = if broadcast && index.is_none() && !peers.is_empty() {
            stats.captures = 1;
            Some(Arc::new(
                self.server.snapshot(|w, e| project(w, peers[0], e))?,
            ))
        } else {
            None
        };
        let mut full: Option<Vec<u8>> = None;
        let mut delta: Option<(Arc<StateFrame<S>>, Vec<u8>)> = None;
        for peer in peers {
            let base = self.previous.get(&peer);
            let frame = if let Some(index) = &index {
                stats.captures += 1;
                Arc::new(StateFrame::capture_subset(
                    world,
                    self.server.stream,
                    self.server.tick(),
                    index.select(peer, base.map(Arc::as_ref)),
                    |e| project(world, peer, e),
                )?)
            } else if let Some(shared) = &shared {
                shared.clone()
            } else {
                stats.captures += 1;
                Arc::new(self.server.snapshot(|w, e| project(w, peer, e))?)
            };
            // A tick alone is not a baseline identity. In particular, switching
            // from peer-specific projection may leave different private rows.
            let reusable = shared.is_some();
            let cached = match base {
                Some(prev) => delta
                    .as_ref()
                    .filter(|(old, _)| Arc::ptr_eq(old, prev))
                    .map(|(_, bytes)| bytes),
                None => full.as_ref(),
            };
            let kind = if base.is_some() {
                stats.deltas += 1;
                DELTA
            } else {
                stats.full += 1;
                FULL
            };
            if let Some(bytes) = cached {
                stats.payload_bytes += bytes.len() as u64;
                self.sockets.send(peer, kind, bytes);
            } else {
                let mut bytes = Vec::new();
                frame.write_to(&mut bytes, base.map(Arc::as_ref))?;
                stats.encodes += 1;
                stats.payload_bytes += bytes.len() as u64;
                self.sockets.send(peer, kind, &bytes);
                if reusable {
                    if let Some(prev) = base {
                        delta = Some((prev.clone(), bytes));
                    } else {
                        full = Some(bytes);
                    }
                }
            }
            self.previous.insert(peer, frame);
        }
        stats.queued_bytes = self.sockets.queued_bytes();
        self.stats = stats;
        self.failed = false;
        Ok(())
    }
}

pub struct RoomClient<S> {
    channel: Channel,
    hello: Option<(NetId, u64, u64, u16)>,
    state: Option<StateFrame<S>>,
    refused: VecDeque<(u64, String)>,
}
impl<S: DeserializeOwned> RoomClient<S> {
    pub async fn connect(addr: SocketAddr) -> io::Result<Self> {
        Ok(Self::new(Channel::connect(addr).await?))
    }
    pub async fn connect_tls(
        addr: SocketAddr,
        identity: crate::transport::Identity,
        name: Option<&str>,
    ) -> io::Result<Self> {
        Ok(Self::new(Channel::connect_tls(addr, identity, name).await?))
    }
    fn new(channel: Channel) -> Self {
        Self {
            channel,
            hello: None,
            state: None,
            refused: VecDeque::new(),
        }
    }
    pub fn id(&self) -> Option<NetId> {
        self.hello.map(|h| h.0)
    }
    pub fn state(&self) -> Option<&StateFrame<S>> {
        self.state.as_ref()
    }
    pub fn rejection(&mut self) -> Option<(u64, String)> {
        self.refused.pop_front()
    }
    pub fn submit(&mut self, tick: u64, input: &impl Serialize) -> io::Result<()> {
        let (_, stream, _, _) = self
            .hello
            .ok_or_else(|| invalid("waiting for server hello"))?;
        let bytes = serde_json::to_vec(&(stream, tick, input))?;
        if bytes.len() > MAX_INPUT {
            return Err(invalid("input too large"));
        }
        self.channel.send(COMMAND, &bytes)
    }
    pub fn poll(&mut self) -> io::Result<usize> {
        let mut frames = 0;
        for _ in 0..32 {
            let Some(packet) = self.channel.receive()? else {
                break;
            };
            match (packet.kind, self.hello) {
                (HELLO, None) => {
                    let (magic, peer, stream, tick, horizon): (u32, NetId, u64, u64, u16) =
                        serde_json::from_slice(&packet.bytes)?;
                    if magic != MAGIC || horizon == 0 {
                        return Err(invalid("incompatible room protocol"));
                    }
                    self.hello = Some((peer, stream, tick, horizon));
                }
                (FULL, Some((_, stream, tick, _))) if self.state.is_none() => {
                    let state = StateFrame::from_bytes(&packet.bytes)?;
                    if state.stream() != stream || state.tick() <= tick {
                        return Err(invalid("invalid server baseline"));
                    }
                    self.state = Some(state);
                    frames += 1;
                }
                (DELTA, Some(_)) => {
                    self.state
                        .as_mut()
                        .ok_or_else(|| invalid("missing baseline"))?
                        .apply_delta_bytes(&packet.bytes)?;
                    frames += 1;
                }
                (REFUSED, Some(_)) => {
                    if self.refused.len() >= 64 {
                        self.refused.pop_front();
                    }
                    self.refused
                        .push_back(serde_json::from_slice(&packet.bytes)?);
                }
                _ => return Err(invalid("unexpected room packet")),
            }
        }
        Ok(frames)
    }
}

/// Generic two-axis authoritative motion used by the standalone host.
/// Units are integer simulation steps, with no rendering or gameplay rules.
#[derive(
    xrack_ecs::Component,
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    Default,
)]
pub struct Position(pub [i64; 2]);
pub type MotionRoom = Room<[i16; 2], Position>;
pub async fn motion_room(
    addr: SocketAddr,
    players: usize,
    dt: std::time::Duration,
) -> io::Result<MotionRoom> {
    let mut app = GameApp::new(dt).map_err(io::Error::other)?;
    app.schedule.add("room.motion", &[], |w, _| {
        let Some(input) = w.remove_resource::<Inputs<[i16; 2]>>() else {
            return;
        };
        for (_, pos, id) in w.join_mut::<Position, NetId>() {
            if let Some(move_by) = input.values.get(id) {
                for (p, &d) in pos.0.iter_mut().zip(move_by) {
                    *p = p.saturating_add(i64::from(d));
                }
            }
        }
    });
    let stream = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos() as u64;
    Room::bind(addr, players, AuthoritativeServer::new(app, stream, 120)).await
}
pub fn step_motion(room: &mut MotionRoom) -> io::Result<()> {
    room.step_broadcast(
        |w, id, joined| {
            if joined {
                w.spawn((id, Position::default()));
            } else {
                let e = w
                    .query::<NetId>()
                    .find_map(|(e, &key)| (key == id).then_some(e));
                if let Some(e) = e {
                    w.despawn(e);
                }
            }
        },
        |_, _, v| v.iter().all(|n| (-1..=1).contains(n)),
        |w, e| w.get::<Position>(e).copied(),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn two_clients_validate_authority_and_rejoin() -> io::Result<()> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?
            .block_on(async {
                let mut server =
                    motion_room("127.0.0.1:0".parse().unwrap(), 3, Duration::from_millis(20))
                        .await?;
                let mut a = RoomClient::<Position>::connect(server.address()?).await?;
                let mut b = RoomClient::<Position>::connect(server.address()?).await?;
                let wait = || tokio::time::sleep(Duration::from_millis(2));
                for _ in 0..50 {
                    step_motion(&mut server)?;
                    wait().await;
                    a.poll()?;
                    b.poll()?;
                    if b.state().is_some_and(|s| s.iter().len() == 2) && a.state().is_some() {
                        break;
                    }
                }
                let id = a.id().unwrap();
                let second = b.id().unwrap();
                assert_ne!(id, second);
                // Switching between personalized and broadcast snapshots must
                // compute separate deltas until all peers share a baseline.
                server.step(
                    |_, _, _| {},
                    |_, _, _| true,
                    |w, peer, e| (w.get::<NetId>(e) == Some(&peer)).then_some(Position::default()),
                )?;
                assert_eq!(server.replication_stats().encodes, 2);
                wait().await;
                for client in [&mut a, &mut b] {
                    client.poll()?;
                    let state = client.state().unwrap();
                    assert_eq!(state.iter().len(), 1);
                    assert!(state.get(client.id().unwrap()).is_some());
                }
                step_motion(&mut server)?;
                assert_eq!(server.replication_stats().encodes, 2);
                step_motion(&mut server)?;
                assert_eq!(server.replication_stats().encodes, 1);
                assert_eq!(server.replication_stats().captures, 1);
                assert_eq!(server.replication_stats().deltas, 2);
                wait().await;
                for client in [&mut a, &mut b] {
                    client.poll()?;
                    assert_eq!(client.state().unwrap().iter().len(), 2);
                }
                let t = server.tick() + 4;
                a.submit(t, &[1, 0])?;
                a.submit(t, &[-1, 1])?;
                b.submit(t, &[100, 0])?;
                b.submit(t + 1, &[0, -1])?;
                for _ in 0..20 {
                    wait().await;
                    step_motion(&mut server)?;
                    a.poll()?;
                    b.poll()?;
                }
                assert_eq!(a.rejection(), Some((t, "Duplicate".into())));
                assert_eq!(b.rejection(), Some((t, "invalid input".into())));
                for c in [&a, &b] {
                    assert_eq!(c.state().unwrap().get(id), Some(&Position([1, 0])));
                    assert_eq!(c.state().unwrap().get(second), Some(&Position([0, -1])));
                }
                drop(a);
                let mut c = RoomClient::<Position>::connect(server.address()?).await?;
                for _ in 0..20 {
                    step_motion(&mut server)?;
                    wait().await;
                    b.poll()?;
                    c.poll()?;
                }
                assert_ne!(c.id(), Some(id));
                assert_eq!(c.state().unwrap().get(id), None);
                assert_eq!(c.state().unwrap().get(second), Some(&Position([0, -1])));
                Ok(())
            })
    }
}
