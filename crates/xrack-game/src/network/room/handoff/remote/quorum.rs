//! Three fixed members, per-player exclusive sessions, durable fencing and
//! majority checkpoints. There is no shared filesystem or elected room.
//! A new writer must lock and fence two stores before its first update.
//! A fence raises the promise without changing the last accepted value.
use super::*;
use tokio::task::JoinSet;

const MAJORITY: usize = 2;
const RETRY: Duration = Duration::from_millis(250);
const GRACE: Duration = Duration::from_millis(30);

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Image<T> {
    promise: u64,
    stamp: [u64; 2],
    value: Option<T>,
}
impl<T: Send + Sync + 'static> Component for Image<T> {}
impl<T: PartialEq> Image<T> {
    fn check(old: Option<&Self>, new: &Self) -> io::Result<()> {
        let valid = match old {
            None => new.promise != 0 && new.stamp == [0; 2] && new.value.is_none(),
            Some(old) if new.promise > old.promise => {
                new.stamp == old.stamp && new.value == old.value
            }
            Some(old) => {
                new.promise == old.promise
                    && new.stamp[0] == new.promise
                    && new.stamp > old.stamp
                    && new.value.is_some()
            }
        };
        if !valid {
            return Err(invalid("stale or conflicting player fence"));
        }
        Ok(())
    }
    fn fence(old: Option<Self>, term: u64) -> Self {
        let mut image = old.unwrap_or(Self {
            promise: 0,
            stamp: [0; 2],
            value: None,
        });
        image.promise = term;
        image
    }
}
// Explicit release also covers an early failure while checking the member
// identity. Closing the last descriptor can be delayed across a process spawn.
struct ReplicaLock(File);
impl Drop for ReplicaLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
pub(super) struct Member<T> {
    pub key: (u64, u8),
    pub check: fn(Option<&T>, &T) -> io::Result<()>,
    _guard: ReplicaLock,
}

/// One independent checkpoint server. Give members 1, 2 and 3 their own
/// durable directories and use the same cluster ID and trusted room policy.
pub struct Replica<T>(Coordinator<Image<T>>);
impl<T: Component + Clone + PartialEq + Serialize + DeserializeOwned> Replica<T> {
    pub async fn bind(
        addr: SocketAddr,
        rooms: usize,
        dir: &Path,
        identity: Identity,
        accounts: Accounts,
        cluster: u64,
        ordinal: u8,
    ) -> io::Result<Self> {
        if cluster == 0 || !(1..=3).contains(&ordinal) {
            return Err(invalid("invalid checkpoint member identity"));
        }
        fs::create_dir_all(dir)?;
        let guard = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("replica.lock"))?;
        guard.try_lock().map_err(io::Error::from)?;
        let guard = ReplicaLock(guard);
        let key = (cluster, ordinal);
        let marker = dir.join("replica.json");
        if marker.try_exists()? {
            if fs::read(&marker)? != serde_json::to_vec(&key)? {
                return Err(invalid(
                    "checkpoint directory belongs to a different replica",
                ));
            }
        } else {
            for entry in fs::read_dir(dir)? {
                if entry?.file_name() != "replica.lock" {
                    return Err(invalid("new replica needs a dedicated empty directory"));
                }
            }
            let mut out = File::create_new(&marker)?;
            out.write_all(&serde_json::to_vec(&key)?)?;
            out.sync_all()?;
            #[cfg(unix)]
            File::open(dir)?.sync_all()?;
        }
        let member = Member {
            key,
            check: Image::<T>::check,
            _guard: guard,
        };
        Ok(Self(
            Coordinator::listen(addr, rooms, dir, identity, accounts, Some(member)).await?,
        ))
    }
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.0.address()
    }
    pub fn poll(&mut self) -> io::Result<()> {
        self.0.poll()
    }
}

/// Current connectivity of a replicated room. A returning peer is excluded
/// until it has caught up to the latest acknowledged player states.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplicaStatus {
    pub ready: [bool; 3],
    pub repairs: u64,
    pub confirmed_ticks: u64,
    pub failed: bool,
}
type Versions = BTreeMap<NetId, [u64; 2]>;
type Join = (usize, io::Result<(Channel, Versions)>);
type Responses<T> = Vec<(usize, Reply<Image<T>>)>;
pub(in crate::network::room) struct Cluster<T> {
    cluster: u64,
    endpoints: [SocketAddr; 3],
    identity: Identity,
    name: Option<String>,
    peers: [Option<Channel>; 3],
    pending: JoinSet<Join>,
    connecting: [bool; 3],
    retry: Instant,
    active: BTreeMap<NetId, Image<T>>,
    failed: bool,
    repairs: u64,
    confirmed_ticks: u64,
}
async fn dial(
    address: SocketAddr,
    identity: Identity,
    name: Option<String>,
    cluster: u64,
    slot: usize,
) -> io::Result<Channel> {
    let mut socket = Channel::connect_tls(address, identity, name.as_deref()).await?;
    socket.send(
        REQUEST,
        &serde_json::to_vec(&Request::<()>::Hello(cluster, slot as u8 + 1))?,
    )?;
    tokio::time::timeout(TIMEOUT, async {
        loop {
            if let Some(msg) = socket.receive()? {
                if msg.kind != RESPONSE
                    || !matches!(serde_json::from_slice(&msg.bytes)?, Reply::<()>::Ack)
                {
                    return Err(invalid("replica handshake failed"));
                }
                return Ok(socket);
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await?
}

impl<T: Component + Clone + PartialEq + Serialize + DeserializeOwned> Cluster<T> {
    pub async fn connect(
        cluster: u64,
        endpoints: [SocketAddr; 3],
        identity: Identity,
        name: Option<&str>,
    ) -> io::Result<Self> {
        if cluster == 0 || endpoints.iter().collect::<BTreeSet<_>>().len() != 3 {
            return Err(invalid(
                "replication requires a nonzero cluster and three distinct endpoints",
            ));
        }
        if !matches!(
            tokio::runtime::Handle::current().runtime_flavor(),
            tokio::runtime::RuntimeFlavor::MultiThread
        ) {
            return Err(invalid("replication requires multithread Tokio"));
        }
        let mut client = Self {
            cluster,
            endpoints,
            identity,
            name: name.map(String::from),
            peers: [None, None, None],
            pending: JoinSet::new(),
            connecting: [false; 3],
            retry: Instant::now(),
            active: Default::default(),
            failed: false,
            repairs: 0,
            confirmed_ticks: 0,
        };
        client.reconnect();
        while !client.pending.is_empty() {
            let join = if client.live() >= MAJORITY {
                match tokio::time::timeout(GRACE, client.pending.join_next()).await {
                    Ok(value) => value,
                    Err(_) => break,
                }
            } else {
                client.pending.join_next().await
            };
            let Some(join) = join else { break };
            let (slot, result) = join.map_err(io::Error::other)?;
            client.connecting[slot] = false;
            client.peers[slot] = result.ok().map(|(socket, _)| socket);
        }
        client.require(client.live())?;
        Ok(client)
    }
    fn live(&self) -> usize {
        self.peers.iter().flatten().count()
    }
    fn reconnect(&mut self) {
        if Instant::now() < self.retry {
            return;
        }
        self.retry = Instant::now() + RETRY;
        for (slot, &addr) in self.endpoints.iter().enumerate() {
            if self.peers[slot].is_some() || self.connecting[slot] {
                continue;
            }
            let identity = self.identity.duplicate();
            let name = self.name.clone();
            let cluster = self.cluster;
            self.connecting[slot] = true;
            let snapshot = self.active.clone();
            self.pending.spawn(async move {
                let result = async {
                    let socket = dial(addr, identity, name, cluster, slot).await?;
                    Self::repair(socket, snapshot).await
                }
                .await;
                (slot, result)
            });
        }
    }
    fn require(&mut self, count: usize) -> io::Result<()> {
        if !self.failed && count >= MAJORITY {
            return Ok(());
        }
        self.failed = true;
        self.peers = [None, None, None];
        self.pending.abort_all();
        Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "lost checkpoint majority; stop this room",
        ))
    }
    // Send to all members before polling any reply. Discard an uncertain
    // channel to prevent its late response from acknowledging another tick.
    fn round(&mut self, requests: Vec<(usize, Request<Image<T>>)>) -> io::Result<Responses<T>> {
        self.require(self.live())?;
        let limit = if requests.len() == 1 {
            GRACE * 3
        } else {
            TIMEOUT
        };
        let mut pending = [false; 3];
        for (slot, request) in requests {
            let Some(peer) = &mut self.peers[slot] else {
                continue;
            };
            let bytes = serde_json::to_vec(&request)?;
            if bytes.len() > MAX_BATCH {
                return Err(invalid("replicated checkpoint exceeds batch budget"));
            }
            if peer.send(REQUEST, &bytes).is_err() {
                self.peers[slot] = None;
            } else {
                pending[slot] = true;
            }
        }
        let mut replies = Vec::new();
        tokio::task::block_in_place(|| {
            let mut deadline = Instant::now() + limit;
            while pending.contains(&true) && Instant::now() < deadline {
                for (slot, waiting) in pending.iter_mut().enumerate() {
                    if !*waiting {
                        continue;
                    }
                    let Some(peer) = &mut self.peers[slot] else {
                        continue;
                    };
                    let reply = match peer.receive() {
                        Ok(None) => continue,
                        Ok(Some(p)) if p.kind == RESPONSE => serde_json::from_slice(&p.bytes).ok(),
                        _ => None,
                    };
                    *waiting = false;
                    if let Some(reply) = reply {
                        replies.push((slot, reply));
                        if replies.len() == MAJORITY {
                            deadline = deadline.min(Instant::now() + GRACE);
                        }
                    } else {
                        self.peers[slot] = None;
                    }
                }
                if pending.contains(&true) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        });
        for (i, waiting) in pending.into_iter().enumerate() {
            if waiting {
                self.peers[i] = None;
            }
        }
        self.require(self.live())?;
        Ok(replies)
    }
    fn all(&mut self, request: Request<Image<T>>) -> io::Result<Responses<T>> {
        self.round((0..3).map(|i| (i, request.clone())).collect())
    }
    fn acknowledge(&mut self, replies: Responses<T>) -> io::Result<()> {
        for (slot, reply) in replies {
            if !matches!(reply, Reply::Ack) {
                self.peers[slot] = None;
            }
        }
        self.require(self.live())
    }
    fn claim(&mut self, id: NetId) -> io::Result<bool> {
        let mut candidates = vec![];
        for (slot, reply) in self.all(Request::Claim(id))? {
            match reply {
                Reply::Granted(image) => candidates.push((slot, image)),
                Reply::Busy => {}
                Reply::Ack => return Err(invalid("unexpected replica claim acknowledgement")),
            }
        }
        if candidates.len() < MAJORITY {
            // Give back every unpaired grant, leaving other players intact.
            let replies = self.round(
                candidates
                    .into_iter()
                    .map(|(i, _)| (i, Request::Release(id)))
                    .collect(),
            )?;
            self.acknowledge(replies)?;
            return Ok(false);
        }
        for i in 0..3 {
            if !candidates.iter().any(|(slot, _)| *slot == i) {
                self.peers[i] = None;
            }
        }
        let newest = candidates
            .iter()
            .filter_map(|(_, v)| v.as_ref())
            .max_by_key(|v| v.stamp);
        if let Some(head) = newest
            && candidates
                .iter()
                .filter_map(|(_, v)| v.as_ref())
                .any(|other| other.stamp == head.stamp && other.value != head.value)
        {
            return Err(invalid("replicas disagree on a checkpoint revision"));
        }
        let max = candidates
            .iter()
            .filter_map(|(_, v)| v.as_ref())
            .map(|v| v.promise)
            .max()
            .unwrap_or(0);
        let term = max
            .checked_add(1)
            .ok_or_else(|| invalid("checkpoint fence exhausted"))?;
        let current = Image {
            promise: term,
            stamp: [term, 0],
            value: newest.and_then(|v| v.value.clone()),
        };
        let requests = candidates
            .into_iter()
            .map(|(i, v)| (i, Request::Commit(vec![(id, Image::fence(v, term))])))
            .collect();
        let replies = self.round(requests)?;
        self.acknowledge(replies)?;
        self.active.insert(id, current);
        Ok(true)
    }
    async fn transfer(
        socket: &mut Channel,
        request: Request<Image<T>>,
    ) -> io::Result<Reply<Image<T>>> {
        let data = serde_json::to_vec(&request)?;
        if data.len() > MAX_BATCH {
            return Err(invalid("oversized repair"));
        }
        socket.send(REQUEST, &data)?;
        tokio::time::timeout(TIMEOUT, async {
            loop {
                if let Some(p) = socket.receive()? {
                    if p.kind != RESPONSE {
                        return Err(invalid("unexpected repair packet"));
                    }
                    return Ok(serde_json::from_slice(&p.bytes)?);
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await?
    }
    // Repair in the reconnect task. Even a replica that never answers
    // cannot hold up the two members still acknowledging the simulation.
    async fn repair(
        mut socket: Channel,
        snapshot: BTreeMap<NetId, Image<T>>,
    ) -> io::Result<(Channel, Versions)> {
        let mut versions = Versions::new();
        for (id, current) in snapshot {
            let Reply::Granted(old) = Self::transfer(&mut socket, Request::Claim(id)).await? else {
                return Err(invalid("replica still busy"));
            };
            versions.insert(id, current.stamp);
            if let Some(saved) = &old
                && (saved.promise > current.promise
                    || saved.stamp > current.stamp
                    || (saved.stamp == current.stamp && saved.value != current.value))
            {
                return Err(invalid(
                    "newer replica state cannot be repaired by this room",
                ));
            }
            if old.as_ref().is_none_or(|s| s.promise < current.promise) {
                let fence = Image::fence(old, current.promise);
                if !matches!(
                    Self::transfer(&mut socket, Request::Commit(vec![(id, fence)])).await?,
                    Reply::Ack
                ) {
                    return Err(invalid("repair fence rejected"));
                }
            } else if old.as_ref() == Some(&current) {
                continue;
            }
            if !matches!(
                Self::transfer(&mut socket, Request::Commit(vec![(id, current)])).await?,
                Reply::Ack
            ) {
                return Err(invalid("repair rejected"));
            }
        }
        Ok((socket, versions))
    }
    fn promote(&mut self, slot: usize, versions: Versions) -> io::Result<()> {
        if versions.len() != self.active.len() {
            return Err(invalid("membership changed during repair"));
        }
        let mut delta = Vec::new();
        for (id, stamp) in versions {
            let image = self
                .active
                .get(&id)
                .filter(|v| v.promise == stamp[0])
                .ok_or_else(|| invalid("player switched rooms during repair"))?;
            if image.stamp != stamp {
                delta.push((id, image.clone()));
            }
        }
        // One bounded catch-up round also checks an idle socket for liveness.
        let replies = self.round(vec![(slot, Request::Commit(delta))])?;
        if !matches!(replies.as_slice(), [(_, Reply::Ack)]) {
            return Err(invalid("repair not acknowledged"));
        }
        self.repairs += 1;
        Ok(())
    }
    fn maintain(&mut self) {
        while let Some(result) = self.pending.try_join_next() {
            let Ok((slot, socket)) = result else {
                continue;
            };
            self.connecting[slot] = false;
            if let Ok((channel, versions)) = socket {
                self.peers[slot] = Some(channel);
                if self.promote(slot, versions).is_err() {
                    self.peers[slot] = None;
                }
            }
        }
        self.reconnect();
    }
}
impl<T: Component + Clone + PartialEq + Serialize + DeserializeOwned> Handoff for Cluster<T> {
    fn replica_status(&self) -> Option<ReplicaStatus> {
        Some(ReplicaStatus {
            ready: std::array::from_fn(|i| self.peers[i].is_some()),
            repairs: self.repairs,
            confirmed_ticks: self.confirmed_ticks,
            failed: self.failed,
        })
    }
    fn acquire(&mut self, id: NetId) -> io::Result<bool> {
        let result = self.claim(id);
        if result.is_err() {
            let _ = self.require(0);
        }
        result
    }
    fn restore(&self, w: &mut World, id: NetId) -> io::Result<()> {
        let current = self
            .active
            .get(&id)
            .ok_or_else(|| invalid("missing replicated owner"))?;
        restore_state(w, id, &current.value)
    }
    fn checkpoint(&mut self, w: &World) -> io::Result<()> {
        let mut seen = BTreeSet::new();
        let mut changes = Vec::new();
        for (_, id, value) in w.join::<NetId, T>() {
            let Some(old) = self.active.get(id) else {
                continue;
            };
            if !seen.insert(*id) {
                return Err(invalid("duplicate replicated player"));
            }
            if old.stamp[1] == 0 || old.value.as_ref() != Some(value) {
                let seq = old.stamp[1]
                    .checked_add(1)
                    .ok_or_else(|| invalid("checkpoint revision exhausted"))?;
                changes.push((
                    *id,
                    Image {
                        promise: old.promise,
                        stamp: [old.promise, seq],
                        value: Some(value.clone()),
                    },
                ));
            }
        }
        if seen.len() != self.active.len() {
            return Err(invalid("replicated player disappeared"));
        }
        let replies = self.all(Request::Commit(changes.clone()))?;
        self.acknowledge(replies)?;
        self.active.extend(changes);
        self.confirmed_ticks += 1;
        self.maintain();
        Ok(())
    }
    fn release(&mut self, id: NetId) -> io::Result<()> {
        let replies = self.all(Request::Release(id))?;
        self.acknowledge(replies)?;
        self.active.remove(&id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fencing_preserves_the_previous_value_and_rejects_late_writes() {
        let first = Image::<u64>::fence(None, 7);
        assert!(Image::check(None, &first).is_ok());
        let state = Image {
            promise: 7,
            stamp: [7, 3],
            value: Some(21),
        };
        assert!(Image::check(Some(&first), &state).is_ok());
        let next = Image::fence(Some(state.clone()), 8);
        assert!(Image::check(Some(&state), &next).is_ok());
        let mut stale = state.clone();
        stale.stamp = [7, 4];
        assert!(Image::check(Some(&next), &stale).is_err());
        let mut forged = next.clone();
        forged.value = Some(999);
        assert!(Image::check(Some(&state), &forged).is_err());
        let saved = Image {
            promise: 8,
            stamp: [8, 1],
            value: Some(22),
        };
        assert!(Image::check(Some(&next), &saved).is_ok());
        assert!(Image::check(Some(&saved), &saved).is_err());
        assert!(Image::check(Some(&saved), &next).is_err());
    }
}
