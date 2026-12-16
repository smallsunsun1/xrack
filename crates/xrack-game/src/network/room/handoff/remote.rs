//! One coordinator serializes ownership across independent room hosts.
//! Every lease is scoped to a verified room connection. A lost acknowledgement
//! terminates the host's stream instead of resuming from an uncertain commit.
use super::*;
use crate::transport::{Accounts, Channel, Event, Identity, Listener};
use std::{
    collections::BTreeSet,
    net::SocketAddr,
    time::{Duration, Instant},
};

mod quorum;
pub(in crate::network::room) use quorum::Cluster;
pub use quorum::{Replica, ReplicaStatus};

const REQUEST: u8 = 60;
const RESPONSE: u8 = 61;
const MAX_BATCH: usize = 2 * MAX_STATE;
const MAX_PLAYERS: usize = 256;
const TIMEOUT: Duration = Duration::from_secs(5);
#[derive(Clone, Serialize, Deserialize)]
enum Request<T> {
    Hello(u64, u8),
    Claim(NetId),
    Commit(Vec<(NetId, T)>),
    Release(NetId),
}
#[derive(Serialize, Deserialize)]
enum Reply<T> {
    Granted(Option<T>),
    Busy,
    Ack,
}
struct Session<T> {
    joined: bool,
    store: Directory<T>,
    last: Instant,
}
/// A single durable writer. Only authenticated accounts with role "room"
/// can issue requests. All participating simulations use the same schema.
pub struct Coordinator<T> {
    sockets: Listener,
    root: PathBuf,
    sessions: BTreeMap<NetId, Session<T>>,
    member: Option<quorum::Member<T>>,
}
impl<T: Component + Clone + PartialEq + Serialize + DeserializeOwned> Coordinator<T> {
    pub async fn bind(
        addr: SocketAddr,
        rooms: usize,
        dir: &Path,
        identity: Identity,
        accounts: Accounts,
    ) -> io::Result<Self> {
        if dir.join("replica.json").try_exists()? {
            return Err(invalid(
                "replica storage cannot be opened by a standalone coordinator",
            ));
        }
        Self::listen(addr, rooms, dir, identity, accounts, None).await
    }
    async fn listen(
        addr: SocketAddr,
        rooms: usize,
        dir: &Path,
        identity: Identity,
        accounts: Accounts,
        member: Option<quorum::Member<T>>,
    ) -> io::Result<Self> {
        let root = Directory::<T>::open(dir)?.root;
        let mut sockets = Listener::bind(addr, rooms, MAX_BATCH).await?;
        sockets.require_tls(identity)?;
        sockets.restrict(accounts)?;
        Ok(Self {
            sockets,
            root,
            sessions: Default::default(),
            member,
        })
    }
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.sockets.address()
    }
    fn handle(
        session: &mut Session<T>,
        bytes: &[u8],
        member: Option<&quorum::Member<T>>,
    ) -> io::Result<Vec<u8>> {
        let store = &mut session.store;
        let reply = match serde_json::from_slice::<Request<T>>(bytes)? {
            Request::Hello(cluster, ordinal)
                if !session.joined && member.is_some_and(|m| m.key == (cluster, ordinal)) =>
            {
                session.joined = true;
                Reply::Ack
            }
            Request::Hello(..) => return Err(invalid("wrong checkpoint replica")),
            _ if !session.joined => return Err(invalid("missing replica handshake")),
            Request::Claim(id) => {
                if id.0 == 0 || store.active.len() >= MAX_PLAYERS || !store.acquire(id)? {
                    Reply::Busy
                } else {
                    Reply::Granted(store.active[&id].saved.clone())
                }
            }
            Request::Release(id) => {
                if !store.active.contains_key(&id) {
                    return Err(invalid("non-owner release"));
                }
                store.release(id)?;
                Reply::Ack
            }
            Request::Commit(rows) => {
                let mut seen = BTreeSet::new();
                if rows.len() > MAX_PLAYERS
                    || rows
                        .iter()
                        .any(|(id, _)| !store.active.contains_key(id) || !seen.insert(*id))
                {
                    return Err(invalid("invalid ownership batch"));
                }
                if let Some(member) = member {
                    for (id, state) in &rows {
                        (member.check)(store.active[id].saved.as_ref(), state)?;
                    }
                }
                for (id, state) in rows {
                    store
                        .active
                        .get_mut(&id)
                        .ok_or_else(|| invalid("missing player lease"))?
                        .save(&id, &state)?;
                }
                Reply::Ack
            }
        };
        session.last = Instant::now();
        Ok(serde_json::to_vec(&reply)?)
    }
    pub fn poll(&mut self) -> io::Result<()> {
        self.sessions.retain(|&id, s| {
            if s.last.elapsed() > TIMEOUT * 2 {
                self.sockets.close(id);
                false
            } else {
                true
            }
        });
        for event in self.sockets.poll()? {
            match event {
                Event::Join(id) if self.sockets.is_room(id) => {
                    self.sessions.insert(
                        id,
                        Session {
                            joined: self.member.is_none(),
                            store: Directory::open(&self.root)?,
                            last: Instant::now(),
                        },
                    );
                }
                Event::Join(id) => self.sockets.close(id),
                Event::Leave(id) => {
                    self.sessions.remove(&id);
                }
                Event::Message(id, packet) => {
                    let result = self
                        .sessions
                        .get_mut(&id)
                        .filter(|_| packet.kind == REQUEST)
                        .ok_or_else(|| invalid("unexpected coordinator packet"))
                        .and_then(|s| Self::handle(s, &packet.bytes, self.member.as_ref()));
                    match result {
                        Ok(data) => self.sockets.send(id, RESPONSE, &data),
                        Err(e) => {
                            eprintln!("Checkpoint session {} closed {e}", id.0);
                            self.sessions.remove(&id);
                            self.sockets.close(id);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

pub(in crate::network::room) struct Remote<T> {
    socket: Option<Channel>,
    active: BTreeMap<NetId, Option<T>>,
    initial: BTreeSet<NetId>,
}
impl<T: Serialize + DeserializeOwned> Remote<T> {
    pub async fn connect(
        addr: SocketAddr,
        identity: Identity,
        name: Option<&str>,
    ) -> io::Result<Self> {
        if !matches!(
            tokio::runtime::Handle::current().runtime_flavor(),
            tokio::runtime::RuntimeFlavor::MultiThread
        ) {
            return Err(invalid("remote handoff requires multithread Tokio"));
        }
        let socket = Channel::connect_tls(addr, identity, name).await?;
        let mut remote = Self {
            socket: Some(socket),
            active: Default::default(),
            initial: Default::default(),
        };
        remote.ack(Request::Commit(vec![]))?;
        Ok(remote)
    }
    fn exchange(&mut self, request: Request<T>) -> io::Result<Reply<T>> {
        let mut socket = self
            .socket
            .take()
            .ok_or_else(|| invalid("lost checkpoint session"))?;
        let packet = serde_json::to_vec(&request)?;
        if packet.len() > MAX_BATCH {
            return Err(invalid("checkpoint batch too large"));
        }
        socket.send(REQUEST, &packet)?;
        let start = Instant::now();
        // The fixed-step interface is synchronous. Yield the reactor worker
        // while waiting for the authority's durable publication barrier.
        let reply = tokio::task::block_in_place(|| {
            loop {
                if let Some(packet) = socket.receive()? {
                    if packet.kind != RESPONSE {
                        return Err(invalid("unexpected checkpoint response"));
                    }
                    break Ok(serde_json::from_slice(&packet.bytes)?);
                }
                if start.elapsed() >= TIMEOUT {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })?;
        self.socket = Some(socket);
        Ok(reply)
    }
    fn ack(&mut self, request: Request<T>) -> io::Result<()> {
        if !matches!(self.exchange(request)?, Reply::Ack) {
            return Err(invalid("missing checkpoint acknowledgement"));
        }
        Ok(())
    }
}
impl<T: Component + Clone + PartialEq + Serialize + DeserializeOwned> Handoff for Remote<T> {
    fn acquire(&mut self, id: NetId) -> io::Result<bool> {
        match self.exchange(Request::Claim(id))? {
            Reply::Granted(value) => {
                self.active.insert(id, value);
                self.initial.insert(id);
                Ok(true)
            }
            Reply::Busy => Ok(false),
            Reply::Ack => Err(invalid("missing ownership grant")),
        }
    }
    fn restore(&self, w: &mut World, id: NetId) -> io::Result<()> {
        restore_state(
            w,
            id,
            self.active
                .get(&id)
                .ok_or_else(|| invalid("missing ownership grant"))?,
        )
    }
    fn checkpoint(&mut self, w: &World) -> io::Result<()> {
        let mut seen = BTreeSet::new();
        let mut rows = vec![];
        for (_, id, state) in w.join::<NetId, T>() {
            let Some(last) = self.active.get(id) else {
                continue;
            };
            if !seen.insert(*id) {
                return Err(invalid("duplicate player entity"));
            }
            if self.initial.contains(id) || last.as_ref() != Some(state) {
                rows.push((*id, state.clone()));
            }
        }
        if seen.len() != self.active.len() {
            return Err(invalid("missing player state component"));
        }
        // Even a stationary player needs a valid lease before replication.
        self.ack(Request::Commit(rows))?;
        self.initial.clear();
        for (_, id, state) in w.join::<NetId, T>() {
            if let Some(saved) = self.active.get_mut(id)
                && saved.as_ref() != Some(state)
            {
                *saved = Some(state.clone());
            }
        }
        Ok(())
    }
    fn release(&mut self, id: NetId) -> io::Result<()> {
        self.ack(Request::Release(id))?;
        self.active.remove(&id);
        self.initial.remove(&id);
        Ok(())
    }
}
