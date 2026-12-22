//! Live Tiled map editing. One serialized authority, bounded revision
//! history, one unacknowledged change per client. Conflicts never drop
//! the local draft or overwrite the committed map.
use crate::{
    map::{MapFile, WorldMap},
    transport::{Channel, Event, Listener, MAP_PACKET, invalid},
};
use std::{collections::VecDeque, io, net::SocketAddr, path::Path, time::Duration};
use xrack_ecs::Registry;

mod project;
use crate::replication::NetId;
use project::upload;
use project::{FETCH, PROJECT, Publication, SUBSCRIBE, serve_chunk};
pub use project::{
    MAX_PROJECT_BYTES,
    upload::{AssetChange, AssetCommit, merge_asset_blocks},
};
use std::collections::{BTreeMap, BTreeSet};
const MAX_RESERVATIONS: usize = 64;
const CURSOR: u8 = 37;
const PRESENCE: u8 = 38;
const GONE: u8 = 39;
const INITIAL: u8 = 32;
const RESERVE_CELL: u8 = 51;
const CELL_STATUS: u8 = 52;
const CELL_DECISION: u8 = 53;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum CellLeaseStatus {
    #[default]
    Idle,
    Pending,
    Held,
    Occupied,
    Outside,
    ReadOnly,
    Expired,
}
const EDIT: u8 = 33;
const COMMITTED: u8 = 34;
const CHANGED: u8 = 35;
const REJECTED: u8 = 36;
const HISTORY: usize = 16;
fn document(revision: u64, map: &WorldMap) -> io::Result<Vec<u8>> {
    let mut bytes = revision.to_le_bytes().to_vec();
    bytes.extend(map.to_scene()?);
    Ok(bytes)
}
fn decode(bytes: &[u8]) -> io::Result<(u64, WorldMap)> {
    let (prefix, data) = bytes
        .split_at_checked(8)
        .ok_or_else(|| invalid("truncated revision"))?;
    let revision = u64::from_le_bytes(prefix.try_into().map_err(|_| invalid("invalid revision"))?);
    Ok((revision, WorldMap::from_scene(data)?))
}
type Cell = [u32; 2];
fn cell(at: [u32; 2]) -> Cell {
    at.map(|v| v / 128)
}
fn check_reservations(
    before: &WorldMap,
    after: &WorldMap,
    blocked: &std::collections::BTreeSet<Cell>,
) -> io::Result<()> {
    if blocked.is_empty() {
        return Ok(());
    }
    let index = |m: &WorldMap| {
        m.objects
            .iter()
            .filter(|p| blocked.contains(&cell(p.at)))
            .map(|p| (p.id, p.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    let old = index(before);
    if old != index(after)
        || old.keys().any(|&id| {
            let memberships = |map: &WorldMap| {
                map.scene
                    .layers
                    .iter()
                    .filter(|(_, l)| l.members.contains(&id))
                    .map(|(k, _)| k.clone())
                    .collect::<Vec<_>>()
            };
            before.label(id) != after.label(id)
                || before.scene.parent_id(id) != after.scene.parent_id(id)
                || before.scene.components(id) != after.scene.components(id)
                || memberships(before) != memberships(after)
        })
    {
        return Err(invalid("region reserved by another editor"));
    }
    Ok(())
}
struct Document {
    revision: u64,
    file: MapFile,
    map: WorldMap,
    history: VecDeque<(u64, WorldMap)>,
}
impl Document {
    fn open(path: &Path, reg: &Registry) -> io::Result<Self> {
        let mut file = MapFile::new(path);
        let map = file.load(|_| Ok(()))?;
        map.validate_components(reg)?;
        map.instantiate_world(reg)?;
        Ok(Self {
            revision: 1,
            file,
            map,
            history: Default::default(),
        })
    }
    fn commit(
        &mut self,
        reg: &Registry,
        bytes: &[u8],
        blocked: &std::collections::BTreeSet<Cell>,
        check: &mut impl FnMut(&WorldMap) -> io::Result<()>,
    ) -> io::Result<Vec<u8>> {
        let (base, draft) = decode(bytes)?;
        draft.validate_components(reg)?;
        let map = if base == self.revision {
            draft
        } else {
            let (_, old) = self
                .history
                .iter()
                .find(|(k, _)| *k == base)
                .ok_or_else(|| invalid("revision expired"))?;
            old.merge_edits(&self.map, &draft, reg)?
        };
        map.validate()?;
        check_reservations(&self.map, &map, blocked)?;
        map.instantiate_world(reg)?;
        check(&map)?;
        let rev = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("revision exhausted"))?;
        let reply = document(rev, &map)?;
        // MapFile also checks for external changes between open and save.
        self.file.save(&map)?;
        self.history
            .push_back((self.revision, std::mem::replace(&mut self.map, map)));
        if self.history.len() > HISTORY {
            self.history.pop_front();
        }
        self.revision = rev;
        Ok(reply)
    }
}
pub struct DocumentServer {
    listener: Listener,
    reservations: BTreeMap<NetId, (usize, BTreeSet<Cell>, std::time::Instant)>,
    docs: Vec<Document>,
    entry: usize,
    active: BTreeMap<NetId, (usize, Option<[u32; 2]>)>,
    publication: Option<std::sync::Arc<Publication>>,
    uploads: Option<upload::Uploads>,
    boot: BTreeMap<NetId, std::sync::Arc<Publication>>,
}
impl DocumentServer {
    pub async fn open(
        addr: SocketAddr,
        limit: usize,
        path: &Path,
        reg: &Registry,
    ) -> io::Result<Self> {
        let doc = Document::open(path, reg)?;
        Ok(Self {
            listener: Listener::bind(addr, limit, MAP_PACKET).await?,
            docs: vec![doc],
            entry: 0,
            active: Default::default(),
            reservations: Default::default(),
            publication: None,
            boot: Default::default(),
            uploads: None,
        })
    }
    pub fn require_tls(mut self, identity: crate::transport::Identity) -> io::Result<Self> {
        self.listener.require_tls(identity)?;
        Ok(self)
    }
    pub fn restrict(mut self, accounts: crate::transport::Accounts) -> io::Result<Self> {
        self.listener.restrict(accounts)?;
        Ok(self)
    }
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.listener.address()
    }
    pub fn document(&self) -> &WorldMap {
        &self.docs[self.entry].map
    }
    pub fn revision(&self) -> u64 {
        self.docs[self.entry].revision
    }
    fn subscribe(&mut self, id: NetId, index: usize) -> io::Result<()> {
        let Some(doc) = self.docs.get(index) else {
            self.listener.close(id);
            return Ok(());
        };
        self.listener
            .send(id, INITIAL, &document(doc.revision, &doc.map)?);
        let joined = serde_json::to_vec(&(id, None::<[u32; 2]>))?;
        for (&peer, &(room, cursor)) in &self.active {
            if room == index {
                self.listener
                    .send(id, PRESENCE, &serde_json::to_vec(&(peer, cursor))?);
                self.listener.send(peer, PRESENCE, &joined);
            }
        }
        self.active.insert(id, (index, None));
        if self.reservations.values().any(|r| r.0 == index) {
            self.send_cells(index)?;
        }
        Ok(())
    }
    fn broadcast(&mut self, room: usize, except: NetId, kind: u8, bytes: &[u8]) {
        for (&id, &(index, _)) in &self.active {
            if id != except && index == room {
                self.listener.send(id, kind, bytes)
            }
        }
    }
    fn send_cells(&mut self, index: usize) -> io::Result<()> {
        let cells = self
            .reservations
            .iter()
            .filter(|(_, (scene, _, _))| *scene == index)
            .flat_map(|(&id, (_, cells, _))| cells.iter().map(move |&at| (id, at)))
            .collect::<Vec<_>>();
        for (&peer, &(scene, _)) in &self.active {
            if scene == index {
                self.listener
                    .send(peer, CELL_STATUS, &serde_json::to_vec(&(peer, &cells))?);
            }
        }
        Ok(())
    }
    pub fn poll(
        &mut self,
        reg: &Registry,
        mut check: impl FnMut(&WorldMap) -> io::Result<()>,
    ) -> io::Result<usize> {
        let mut edits = 0;
        let now = std::time::Instant::now();
        let mut expired = std::collections::BTreeSet::new();
        self.reservations.retain(|_, (room, _, until)| {
            if *until <= now {
                expired.insert(*room);
                false
            } else {
                true
            }
        });
        for room in expired {
            self.send_cells(room)?;
        }
        let mut seen = std::collections::BTreeSet::new();
        for event in self.listener.poll()? {
            match event {
                Event::Join(id) => {
                    if let Some(p) = &self.publication {
                        self.boot.insert(id, p.clone());
                        self.listener.send(id, PROJECT, &p.header)
                    } else {
                        self.subscribe(id, 0)?
                    }
                }
                Event::Leave(id) => {
                    self.abandon_asset(id);
                    if let Some((room, _, _)) = self.reservations.remove(&id) {
                        self.send_cells(room)?;
                    }
                    self.boot.remove(&id);
                    if let Some((room, _)) = self.active.remove(&id) {
                        self.broadcast(room, id, GONE, &id.0.to_le_bytes())
                    }
                }
                Event::Message(id, msg) => {
                    let Some(&(index, old)) = self.active.get(&id) else {
                        match (msg.kind, self.boot.get(&id)) {
                            (FETCH, Some(p)) => serve_chunk(&mut self.listener, p, id, &msg.bytes),
                            (SUBSCRIBE, Some(_)) if msg.bytes.len() == 4 => {
                                let mut b = [0; 4];
                                b.copy_from_slice(&msg.bytes);
                                self.subscribe(id, u32::from_le_bytes(b) as usize)?;
                                if let Some(bootstrap) = self.boot.remove(&id)
                                    && let Some(current) = &self.publication
                                    && bootstrap.generation() != current.generation()
                                {
                                    self.listener.send(id, project::REVISION, &current.header);
                                }
                            }
                            _ => self.listener.close(id),
                        }
                        continue;
                    };
                    if msg.kind == RESERVE_CELL {
                        if msg.bytes.len() > MAX_RESERVATIONS * 26 + 2 {
                            self.listener.close(id);
                            continue;
                        }
                        let Ok(request) = serde_json::from_slice::<BTreeSet<Cell>>(&msg.bytes)
                        else {
                            self.listener.close(id);
                            continue;
                        };
                        if request.len() > MAX_RESERVATIONS {
                            self.listener.close(id);
                            continue;
                        }
                        // The authoritative ownership snapshot precedes the result.
                        // Rejection preserves the previous lease and its deadline.
                        let result = if request.is_empty() {
                            self.reservations.remove(&id);
                            0
                        } else if !self.listener.can_edit(id) {
                            1
                        } else if !self.docs[index].map.extent().is_some_and(|size| {
                            request
                                .iter()
                                .all(|pos| (0..2).all(|i| pos[i] < size[i].div_ceil(128)))
                        }) {
                            2
                        } else if self.reservations.iter().any(|(&owner, (room, cells, _))| {
                            owner != id && *room == index && !request.is_disjoint(cells)
                        }) {
                            3
                        } else {
                            self.reservations
                                .insert(id, (index, request, now + Duration::from_secs(60)));
                            4
                        };
                        self.send_cells(index)?;
                        self.listener.send(id, CELL_DECISION, &[result]);
                        continue;
                    }
                    if msg.kind == upload::LEASE {
                        self.reserve_asset(id, &msg.bytes);
                        continue;
                    }
                    if msg.kind == upload::PUSH {
                        self.stage_asset(id, msg.bytes);
                        continue;
                    }
                    if msg.kind == project::REQUEST
                        && let Some(p) = &self.publication
                    {
                        p.serve(&mut self.listener, id, &msg.bytes);
                        continue;
                    }
                    if msg.kind == CURSOR {
                        let Ok(position) = serde_json::from_slice::<Option<[u32; 2]>>(&msg.bytes)
                        else {
                            self.listener.close(id);
                            continue;
                        };
                        if old != position {
                            if let Some([x, y]) = position
                                && let Some([w, h]) = self.docs[index].map.extent()
                                && (x >= w || y >= h)
                            {
                                continue;
                            }
                            self.active.insert(id, (index, position));
                            self.broadcast(
                                index,
                                id,
                                PRESENCE,
                                &serde_json::to_vec(&(id, position))?,
                            );
                        }
                        continue;
                    }
                    if msg.kind != EDIT || !seen.insert(id) {
                        self.listener.close(id);
                        continue;
                    }
                    if !self.listener.can_edit(id) {
                        self.listener.send(id, REJECTED, b"read-only account");
                        continue;
                    }
                    let blocked = self
                        .reservations
                        .iter()
                        .filter(|&(&owner, (room, _, _))| owner != id && *room == index)
                        .flat_map(|(_, (_, cells, _))| cells.iter().copied())
                        .collect();
                    match self.docs[index].commit(reg, &msg.bytes, &blocked, &mut check) {
                        Ok(bytes) => {
                            edits += 1;
                            self.listener.send(id, COMMITTED, &bytes);
                            self.broadcast(index, id, CHANGED, &bytes);
                        }
                        Err(err) => self.listener.send(id, REJECTED, err.to_string().as_bytes()),
                    }
                }
            }
        }
        self.finish_asset();
        Ok(edits)
    }
}

pub struct Collaborator {
    lease_status: CellLeaseStatus,
    outstanding_leases: usize,
    cells: Vec<(NetId, Cell)>,
    own: Option<NetId>,
    assets: project::AssetStore,
    scene: Option<String>,
    cursors: BTreeMap<NetId, Option<[u32; 2]>>,
    cursor: Option<[u32; 2]>,
    channel: Channel,
    revision: u64,
    remote: WorldMap,
    based_on: WorldMap,
    pending: Option<WorldMap>,
    conflict: Option<String>,
}
#[derive(Debug)]
pub enum Update {
    Idle,
    Sent,
    Saved,
    Assets,
    Replace(Box<WorldMap>),
    Conflict(String),
}
impl Collaborator {
    pub async fn connect(addr: SocketAddr) -> io::Result<Self> {
        Self::subscribe(Channel::connect(addr).await?, None).await
    }
    pub async fn connect_tls(
        addr: SocketAddr,
        identity: crate::transport::Identity,
        name: Option<&str>,
    ) -> io::Result<Self> {
        Self::subscribe(Channel::connect_tls(addr, identity, name).await?, None).await
    }
    /// Reserve one 128-unit editing cell for 60 seconds, or release it.
    /// The authoritative result arrives via sync; an occupied cell is not stolen.
    pub fn reserve_cell(&mut self, at: Option<Cell>) -> io::Result<()> {
        self.reserve_cells(at)
    }
    /// Replace the entire selection atomically. An empty set releases the lease.
    /// Wait for reserved_cells() to reflect the request before assuming ownership.
    pub fn reserve_cells(&mut self, cells: impl IntoIterator<Item = Cell>) -> io::Result<()> {
        let mut selection = BTreeSet::new();
        for at in cells {
            selection.insert(at);
            if selection.len() > MAX_RESERVATIONS {
                return Err(invalid("Select at most 64 collaboration cells"));
            }
        }
        self.channel
            .send(RESERVE_CELL, &serde_json::to_vec(&selection)?)?;
        self.outstanding_leases += 1;
        Ok(())
    }
    /// The last selection request and the currently held set are distinct.
    pub fn cell_lease_status(&self) -> CellLeaseStatus {
        if self.outstanding_leases == 0 {
            self.lease_status
        } else {
            CellLeaseStatus::Pending
        }
    }
    pub fn reserved_cells(&self) -> impl Iterator<Item = (Cell, NetId, bool)> + '_ {
        self.cells
            .iter()
            .map(|&(id, pos)| (pos, id, Some(id) == self.own))
    }
    pub fn set_cursor(&mut self, point: Option<[u32; 2]>) -> io::Result<()> {
        if self.cursor != point {
            self.channel.send(CURSOR, &serde_json::to_vec(&point)?)?;
            self.cursor = point;
        }
        Ok(())
    }
    pub fn cursors(&self) -> &BTreeMap<NetId, Option<[u32; 2]>> {
        &self.cursors
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn document(&self) -> &WorldMap {
        &self.remote
    }
    pub fn review_edits(
        &self,
        local: &WorldMap,
        revision: u64,
        reg: &xrack_ecs::Registry,
        resolve: impl FnMut(crate::map::EditConflict) -> io::Result<crate::map::EditChoice>,
    ) -> io::Result<WorldMap> {
        if !self.conflicted() || self.pending.is_some() || revision != self.revision {
            return Err(invalid(
                "The shared revision changed, check for conflicts again",
            ));
        }
        self.based_on
            .merge_resolving(local, &self.remote, reg, resolve)
    }
    pub fn conflicted(&self) -> bool {
        self.conflict.is_some()
    }
    /// Explicit user resolution after exporting or otherwise preserving the local draft.
    pub fn accept_remote(&mut self) -> io::Result<WorldMap> {
        if self.pending.is_some() {
            return Err(invalid("waiting for commit"));
        }
        self.conflict = None;
        self.based_on = self.remote.clone();
        Ok(self.remote.clone())
    }
    /// Call on the editor's owner thread. Idle polling performs no disk or blocking I/O.
    pub fn sync(&mut self, local: &WorldMap, reg: &Registry) -> io::Result<Update> {
        let mut changed = false;
        for _ in 0..16 {
            let Some(msg) = self.channel.receive()? else {
                break;
            };
            match msg.kind {
                CELL_STATUS => {
                    let (me, list): (NetId, Vec<(NetId, Cell)>) =
                        serde_json::from_slice(&msg.bytes)?;
                    let was_held = self.reserved_cells().any(|(_, _, own)| own);
                    self.own = Some(me);
                    self.cells = list;
                    if was_held && !self.reserved_cells().any(|(_, _, own)| own) {
                        self.lease_status = CellLeaseStatus::Expired;
                    }
                }
                CELL_DECISION => {
                    self.outstanding_leases = self
                        .outstanding_leases
                        .checked_sub(1)
                        .ok_or_else(|| invalid("Unsolicited lease result"))?;
                    self.lease_status = match msg.bytes.as_slice() {
                        [0] => CellLeaseStatus::Idle,
                        [1] => CellLeaseStatus::ReadOnly,
                        [2] => CellLeaseStatus::Outside,
                        [3] => CellLeaseStatus::Occupied,
                        [4] => CellLeaseStatus::Held,
                        _ => return Err(invalid("Invalid lease result")),
                    };
                }
                upload::SAVED | upload::DENIED => self.assets.acknowledge(msg.kind, &msg.bytes)?,
                project::REVISION | project::PART => {
                    self.assets
                        .receive(&mut self.channel, msg.kind, &msg.bytes)?;
                    if self.assets.changed() {
                        return Ok(Update::Assets);
                    }
                }
                PRESENCE => {
                    let (id, point) =
                        serde_json::from_slice::<(NetId, Option<[u32; 2]>)>(&msg.bytes)?;
                    if self.cursors.len() >= 256 && !self.cursors.contains_key(&id) {
                        return Err(invalid("room membership exceeded"));
                    }
                    self.cursors.insert(id, point);
                }
                GONE if msg.bytes.len() == 8 => {
                    let mut bytes = [0; 8];
                    bytes.copy_from_slice(&msg.bytes);
                    self.cursors.remove(&NetId(u64::from_le_bytes(bytes)));
                }
                REJECTED if self.pending.is_some() => {
                    self.pending = None;
                    let reason = String::from_utf8_lossy(&msg.bytes).to_string();
                    self.conflict = Some(reason.clone());
                    return Ok(Update::Conflict(reason));
                }
                COMMITTED | CHANGED => {
                    let (revision, map) = decode(&msg.bytes)?;
                    if self.revision.checked_add(1) != Some(revision) {
                        return Err(invalid("out of order edit"));
                    }
                    if msg.kind == COMMITTED {
                        self.based_on = self
                            .pending
                            .take()
                            .ok_or_else(|| invalid("unexpected commit"))?;
                    }
                    self.remote = map;
                    self.revision = revision;
                    changed = true;
                }
                _ => return Err(invalid("unexpected editor packet")),
            }
        }
        if self.assets.downloading() || self.pending.is_some() || self.conflict.is_some() {
            return Ok(Update::Idle);
        }
        if self.based_on != self.remote {
            let merged = if local == &self.based_on {
                self.remote.clone()
            } else {
                match self.based_on.merge_edits(local, &self.remote, reg) {
                    Ok(map) => map,
                    Err(e) => {
                        self.conflict = Some(e.to_string());
                        return Ok(Update::Conflict(e.to_string()));
                    }
                }
            };
            self.based_on = self.remote.clone();
            return Ok(Update::Replace(Box::new(merged)));
        }
        if local == &self.remote {
            return Ok(if changed { Update::Saved } else { Update::Idle });
        }
        self.channel.send(EDIT, &document(self.revision, local)?)?;
        self.pending = Some(local.clone());
        Ok(Update::Sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_edits_conflict_and_external_disk_change() -> io::Result<()> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?
            .block_on(async {
                let path =
                    std::env::temp_dir().join(format!("xrack-sync-{}.xrscene", std::process::id()));
                let mut map = WorldMap::new([16, 16], [16, 16])?;
                let first = map.place("a", [1, 1])?;
                let second = map.place("b", [2, 2])?;
                MapFile::new(&path).save(&map)?;
                let reg = Registry::default();
                let mut host =
                    DocumentServer::open("127.0.0.1:0".parse().unwrap(), 4, &path, &reg).await?;
                let addr = host.address()?;
                let connect = tokio::spawn(async move {
                    Ok::<_, io::Error>((
                        Collaborator::connect(addr).await?,
                        Collaborator::connect(addr).await?,
                    ))
                });
                let wait = || tokio::time::sleep(Duration::from_millis(2));
                for _ in 0..200 {
                    host.poll(&reg, |_| Ok(()))?;
                    if connect.is_finished() {
                        break;
                    }
                    wait().await;
                }
                let (mut a, mut b) = connect.await??;
                let mut left = a.document().clone();
                let mut right = b.document().clone();
                left.get_mut(first).unwrap().at = [101, 101];
                right.get_mut(second).unwrap().at = [102, 102];
                for turn in 0..2 {
                    if turn == 1 {
                        left.get_mut(first).unwrap().at = [103, 0];
                        right.get_mut(first).unwrap().at = [104, 0];
                    }
                    assert!(matches!(a.sync(&left, &reg)?, Update::Sent));
                    assert!(matches!(b.sync(&right, &reg)?, Update::Sent));
                    for _ in 0..50 {
                        wait().await;
                        host.poll(&reg, |_| Ok(()))?;
                        if let Update::Replace(m) = a.sync(&left, &reg)? {
                            left = *m;
                        }
                        if let Update::Replace(m) = b.sync(&right, &reg)? {
                            right = *m;
                        }
                    }
                    if turn == 0 {
                        assert_eq!(host.revision(), 3);
                        assert_eq!(&left, host.document());
                        assert_eq!(left, right);
                        assert_eq!(left.objects[0].at, [101, 101]);
                        assert_eq!(left.objects[1].at, [102, 102]);
                    }
                }
                assert_ne!(a.conflicted(), b.conflicted());
                assert_ne!(left, right);
                assert_eq!(host.revision(), 4);
                let mut draft = a.accept_remote()?;
                std::fs::write(&path, b"external edit")?;
                draft.get_mut(first).unwrap().at = [99, 99];
                for _ in 0..30 {
                    a.sync(&draft, &reg)?;
                    wait().await;
                    host.poll(&reg, |_| Ok(()))?;
                }
                assert!(a.conflicted());
                assert_eq!(std::fs::read(&path)?, b"external edit");
                std::fs::remove_file(path)
            })
    }
}
