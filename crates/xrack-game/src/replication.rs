//! Keyed full frames and incremental state replication. Keys belong to the
//! game protocol, never to an ECS allocator. Peers choose the payload schema
//! and what may cross the network (including fog of war).
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
};
use xrack_ecs::{Component, Entity, World};

pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_ENTITIES: usize = 65_536;
const VERSION: u8 = 1;
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}

/// A stable application key, unique throughout the lifetime of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Component)]
pub struct NetId(pub u64);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row<T> {
    id: NetId,
    parent: Option<NetId>,
    value: T,
}
/// A stream identifies one authoritative timeline. Use a fresh stream on
/// restart or rollback. A sender must never reuse a tick for a different state.
#[derive(Clone, Debug, PartialEq)]
pub struct StateFrame<T> {
    stream: u64,
    tick: u64,
    rows: BTreeMap<NetId, Row<T>>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet<T> {
    version: u8,
    stream: u64,
    base: Option<u64>,
    tick: u64,
    put: Vec<Row<T>>,
    remove: Vec<NetId>,
}

fn validate(parents: &BTreeMap<NetId, Option<NetId>>) -> io::Result<()> {
    if parents.len() > MAX_ENTITIES {
        return Err(invalid("too many replicated entities"));
    }
    let mut complete = BTreeSet::new();
    for &start in parents.keys() {
        if complete.contains(&start) {
            continue;
        }
        let mut seen = BTreeSet::new();
        let mut next = Some(start);
        while let Some(id) = next {
            if complete.contains(&id) {
                break;
            }
            if !seen.insert(id) {
                return Err(invalid("replicated hierarchy cycle"));
            }
            next = *parents
                .get(&id)
                .ok_or_else(|| invalid("missing replicated parent"))?;
        }
        complete.extend(seen);
    }
    Ok(())
}

impl<T> StateFrame<T> {
    /// Build a frame for hosts whose stable IDs already live in a scene
    /// catalog. Validate the projected hierarchy before encoding a packet.
    pub fn from_rows(
        stream: u64,
        tick: u64,
        entries: impl IntoIterator<Item = (NetId, Option<NetId>, T)>,
    ) -> io::Result<Self> {
        let mut rows = BTreeMap::new();
        for (id, parent, value) in entries {
            if rows.len() >= MAX_ENTITIES || rows.insert(id, Row { id, parent, value }).is_some() {
                return Err(invalid("duplicate or oversized network roster"));
            }
        }
        let frame = Self { stream, tick, rows };
        validate(&frame.parents())?;
        Ok(frame)
    }
    /// Only entities with a NetId selected by the projection participate.
    /// A selected child needs its parent in the same projection.
    pub fn capture(
        world: &World,
        stream: u64,
        tick: u64,
        project: impl FnMut(Entity) -> Option<T>,
    ) -> io::Result<Self> {
        Self::capture_subset(
            world,
            stream,
            tick,
            world.query::<NetId>().map(|(e, &id)| (e, id)),
            project,
        )
    }
    pub(crate) fn capture_subset(
        world: &World,
        stream: u64,
        tick: u64,
        selected: impl IntoIterator<Item = (Entity, NetId)>,
        mut project: impl FnMut(Entity) -> Option<T>,
    ) -> io::Result<Self> {
        crate::app::check_committed_world(world)?;
        let mut rows = BTreeMap::new();
        let key = world.lookup::<NetId>();
        let mut keys = BTreeSet::new();
        for (entity, id) in selected {
            if !keys.insert(id) {
                return Err(invalid("duplicate network ID"));
            }
            let Some(value) = project(entity) else {
                continue;
            };
            let parent = world
                .parent(entity)
                .map(|p| {
                    key(p)
                        .copied()
                        .ok_or_else(|| invalid("replicated parent needs NetId"))
                })
                .transpose()?;
            rows.insert(id, Row { id, parent, value });
            if rows.len() > MAX_ENTITIES {
                return Err(invalid("too many replicated entities"));
            }
        }
        let frame = Self { stream, tick, rows };
        validate(&frame.parents())?;
        Ok(frame)
    }
    pub(crate) fn roots(stream: u64, tick: u64, values: BTreeMap<NetId, T>) -> io::Result<Self> {
        if values.len() > MAX_ENTITIES {
            return Err(invalid("too many replicated roots"));
        }
        Ok(Self {
            stream,
            tick,
            rows: values
                .into_iter()
                .map(|(id, value)| {
                    (
                        id,
                        Row {
                            id,
                            parent: None,
                            value,
                        },
                    )
                })
                .collect(),
        })
    }
    fn parents(&self) -> BTreeMap<NetId, Option<NetId>> {
        self.rows
            .iter()
            .map(|(&id, row)| (id, row.parent))
            .collect()
    }
    pub fn stream(&self) -> u64 {
        self.stream
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn get(&self, id: NetId) -> Option<&T> {
        self.rows.get(&id).map(|r| &r.value)
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (NetId, Option<NetId>, &T)> {
        self.rows.values().map(|r| (r.id, r.parent, &r.value))
    }
}

impl<T: Serialize + PartialEq> StateFrame<T> {
    /// Send a full snapshot with None, or a delta against an acknowledged
    /// frame. The byte count includes the little-endian length prefix.
    pub fn write_to(&self, mut writer: impl Write, base: Option<&Self>) -> io::Result<usize> {
        if base.is_some_and(|b| b.stream != self.stream || b.tick >= self.tick) {
            return Err(invalid("invalid snapshot base"));
        }
        let packet = Packet {
            version: VERSION,
            stream: self.stream,
            tick: self.tick,
            base: base.map(Self::tick),
            put: self
                .rows
                .values()
                .filter(|r| base.and_then(|b| b.rows.get(&r.id)) != Some(*r))
                .map(|r| Row {
                    id: r.id,
                    parent: r.parent,
                    value: &r.value,
                })
                .collect(),
            remove: base
                .into_iter()
                .flat_map(|b| b.rows.keys())
                .filter(|id| !self.rows.contains_key(id))
                .copied()
                .collect(),
        };
        let bytes = serde_json::to_vec(&packet)?;
        if bytes.len() > MAX_FRAME_BYTES {
            return Err(invalid("replication packet too large"));
        }
        writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
        writer.write_all(&bytes)?;
        Ok(bytes.len() + 4)
    }
}
impl<T: DeserializeOwned> Packet<T> {
    fn read(mut reader: impl Read) -> io::Result<Self> {
        let mut header = [0; 4];
        reader.read_exact(&mut header)?;
        let len = u32::from_le_bytes(header) as usize;
        if len == 0 || len > MAX_FRAME_BYTES {
            return Err(invalid("invalid replication length"));
        }
        let mut data = vec![0; len];
        reader.read_exact(&mut data)?;
        Self::decode(&data)
    }
    fn framed(bytes: &[u8]) -> io::Result<Self> {
        let (header, data) = bytes
            .split_first_chunk::<4>()
            .ok_or_else(|| invalid("missing replication length"))?;
        if data.is_empty()
            || data.len() > MAX_FRAME_BYTES
            || u32::from_le_bytes(*header) as usize != data.len()
        {
            return Err(invalid("invalid replication length"));
        }
        Self::decode(data)
    }
    fn decode(data: &[u8]) -> io::Result<Self> {
        let packet: Self = serde_json::from_slice(data)?;
        if packet.version != VERSION
            || packet.put.len() > MAX_ENTITIES
            || packet.remove.len() > MAX_ENTITIES
        {
            return Err(invalid("invalid replication header"));
        }
        Ok(packet)
    }
}
impl<T: DeserializeOwned> StateFrame<T> {
    pub fn read_from(reader: impl Read) -> io::Result<Self> {
        Self::full(Packet::read(reader)?)
    }
    /// Decode one complete length-prefixed message from an existing transport
    /// buffer. A trailing second packet is an error. Use read_from for streams.
    pub fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        Self::full(Packet::framed(bytes)?)
    }
    fn full(packet: Packet<T>) -> io::Result<Self> {
        if packet.base.is_some() || !packet.remove.is_empty() {
            return Err(invalid("full state required"));
        }
        let mut frame = Self {
            stream: packet.stream,
            tick: packet.tick,
            rows: BTreeMap::new(),
        };
        frame.commit(packet)?;
        Ok(frame)
    }
    /// Validate the entire delta, including the final hierarchy, before
    /// changing any live state. A gap requires a new full snapshot.
    pub fn apply_delta(&mut self, reader: impl Read) -> io::Result<()> {
        self.delta(Packet::read(reader)?)
    }
    /// Apply one framed delta without copying its serialized body.
    pub fn apply_delta_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.delta(Packet::framed(bytes)?)
    }
    fn delta(&mut self, packet: Packet<T>) -> io::Result<()> {
        if packet.stream != self.stream
            || packet.base != Some(self.tick)
            || packet.tick <= self.tick
        {
            return Err(invalid("wrong stream or out-of-order delta"));
        }
        self.commit(packet)
    }
    fn commit(&mut self, packet: Packet<T>) -> io::Result<()> {
        // Motion-only updates keep the already validated entity graph. Verify
        // every key and parent *before* the first write, including uniqueness.
        // Dense and sparse inputs both retain the original hierarchy checks
        // on insertion, removal, reparenting or noncanonical ordering.
        if packet.remove.is_empty() && packet.put.len() <= self.rows.len() {
            let dense = packet.put.len() == self.rows.len();
            let same = if dense {
                self.rows
                    .values()
                    .zip(&packet.put)
                    .all(|(a, b)| a.id == b.id && a.parent == b.parent)
            } else {
                packet.put.windows(2).all(|p| p[0].id < p[1].id)
                    && packet.put.iter().all(|row| {
                        self.rows
                            .get(&row.id)
                            .is_some_and(|old| old.parent == row.parent)
                    })
            };
            if same {
                if dense {
                    for (slot, updated) in self.rows.values_mut().zip(packet.put) {
                        slot.value = updated.value;
                    }
                } else {
                    for row in packet.put {
                        self.rows.insert(row.id, row);
                    }
                }
                self.tick = packet.tick;
                return Ok(());
            }
        }
        let mut parents = self.parents();
        let mut edits = BTreeSet::new();
        for &id in &packet.remove {
            if !edits.insert(id) || parents.remove(&id).is_none() {
                return Err(invalid("unknown or duplicate removal"));
            }
        }
        for row in &packet.put {
            if !edits.insert(row.id) {
                return Err(invalid("duplicate replicated edit"));
            }
            parents.insert(row.id, row.parent);
        }
        validate(&parents)?;
        for id in packet.remove {
            self.rows.remove(&id);
        }
        for row in packet.put {
            self.rows.insert(row.id, row);
        }
        self.tick = packet.tick;
        Ok(())
    }
}

/// Each receiver owns only its mirrored entities. Unrelated world objects
/// and auxiliary components on surviving entities are left alone.
pub struct Replica<T> {
    payload: std::marker::PhantomData<fn() -> T>,
    cursor: Option<(u64, u64)>,
    entities: BTreeMap<NetId, Entity>,
}
impl<T> Default for Replica<T> {
    fn default() -> Self {
        Self {
            cursor: None,
            entities: BTreeMap::new(),
            payload: std::marker::PhantomData,
        }
    }
}
impl<T: Component + Clone + PartialEq> Replica<T> {
    pub fn entity(&self, id: NetId) -> Option<Entity> {
        self.entities.get(&id).copied()
    }
    pub fn clear(&mut self, world: &mut World) {
        for id in std::mem::take(&mut self.entities).into_values() {
            world.despawn(id);
        }
        self.cursor = None;
    }
    pub fn sync(&mut self, world: &mut World, frame: &StateFrame<T>) -> io::Result<()> {
        if std::any::TypeId::of::<T>() == std::any::TypeId::of::<NetId>() {
            return Err(invalid("payload conflicts with network ID"));
        }
        if let Some((stream, tick)) = self.cursor {
            if frame.stream != stream {
                self.clear(world);
            } else if frame.tick < tick {
                return Err(invalid("stale replica state"));
            }
        }
        self.entities.retain(|key, id| {
            if !frame.rows.contains_key(key) {
                world.despawn(*id);
                return false;
            }
            world.contains(*id)
        });
        for (key, _, value) in frame.iter() {
            if let Some(&id) = self.entities.get(&key) {
                if world.get::<NetId>(id) != Some(&key) {
                    let _ = world.insert(id, key);
                }
                if world.get::<T>(id) != Some(value) {
                    let _ = world.insert(id, value.clone());
                }
            } else {
                self.entities.insert(key, world.spawn((key, value.clone())));
            }
        }
        let links = frame
            .iter()
            .filter_map(|(key, parent, _)| {
                let child = self.entities[&key];
                let target = parent.map(|p| self.entities[&p]);
                (world.parent(child) != target).then_some((child, target))
            })
            .collect::<Vec<_>>();
        world.set_parents(links).map_err(io::Error::other)?;
        self.cursor = Some((frame.stream, frame.tick));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{ObjectLayer, Placement, WorldMap};
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn authored_prefab_links_and_incremental_replication_cross_a_real_socket() -> io::Result<()> {
        let mut map = WorldMap::new([30, 30], [32, 32])?;
        let child = map.place("lamp", [50, 50])?;
        let parent = map.place("hall", [60, 70])?;
        map.reparent(child, Some(parent))?;
        let template = map.capture_prefab("base".into(), &[child, parent])?;
        let group = map.instantiate(template, [280, 270])?;
        let mut world = World::new();
        let mut layer = ObjectLayer::default();
        for i in 0..24 {
            map.place("tree", [300 + i, 200])?;
        }
        layer.sync(&mut world, &map)?;
        assert_eq!(
            world.parent(layer.entity(group[1]).unwrap()),
            layer.entity(group[0])
        );
        for pt in &map.objects {
            let _ = world.insert(layer.entity(pt.id).unwrap(), NetId(pt.id as u64));
        }
        let frame =
            |w: &World, tick| StateFrame::capture(w, 21, tick, |e| w.get::<Placement>(e).cloned());
        let base = frame(&world, 10)?;
        let old = layer.entity(child).unwrap();
        map.reparent(child, None)?;
        map.get_mut(child).unwrap().at = [100, 120];
        let last = map.objects.last().unwrap().id;
        map.remove(last);
        let changes = layer.sync(&mut world, &map)?;
        assert_eq!(changes.reparented, [old]);
        assert_eq!(world.parent(old), None);
        let new = frame(&world, 11)?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let sender = std::thread::spawn(move || -> io::Result<_> {
            let (mut socket, _) = listener.accept()?;
            let total = base.write_to(&mut socket, None)?;
            let delta = new.write_to(&mut socket, Some(&base))?;
            Ok((total, delta))
        });
        let mut socket = TcpStream::connect(addr)?;
        let mut snapshot = StateFrame::<Placement>::read_from(&mut socket)?;
        let mut mirror = Replica::default();
        let mut client = World::new();
        let local = client.spawn(());
        mirror.sync(&mut client, &snapshot)?;
        let id = mirror.entity(NetId(child as u64)).unwrap();
        assert_ne!(id, old);
        assert_eq!(client.parent(id), mirror.entity(NetId(parent as u64)));
        let before = client.revision();
        snapshot.apply_delta(&mut socket)?;
        mirror.sync(&mut client, &snapshot)?;
        assert_eq!(client.parent(id), None);
        assert_eq!(client.get::<Placement>(id).unwrap().at, [100, 120]);
        assert_eq!(client.changed::<Placement>(before).count(), 1);
        assert!(mirror.entity(NetId(last as u64)).is_none());
        assert!(client.contains(local));
        let (full, delta) = sender.join().unwrap()?;
        assert!(delta < full);
        let revision = client.revision();
        mirror.sync(&mut client, &snapshot)?;
        assert_eq!(client.revision(), revision);
        Ok(())
    }
    #[test]
    fn invalid_or_late_packets_never_modify_the_last_good_frame() -> io::Result<()> {
        let mut w = World::new();
        let a = w.spawn((NetId(1),));
        let c = w.spawn_child(a, (NetId(2),)).unwrap();
        let mut current = StateFrame::capture(&w, 5, 10, |_| Some(42u32))?;
        let original = current.clone();
        let encode = |p: &Packet<u32>| {
            let bytes = serde_json::to_vec(p).unwrap();
            let mut data = (bytes.len() as u32).to_le_bytes().to_vec();
            data.extend(bytes);
            data
        };
        let mut packet = Packet {
            version: VERSION,
            stream: 5,
            base: Some(10),
            tick: 11,
            put: vec![Row {
                id: NetId(1),
                parent: Some(NetId(2)),
                value: 24,
            }],
            remove: vec![],
        };
        assert!(current.apply_delta(encode(&packet).as_slice()).is_err());
        packet.put.clear();
        packet.remove.push(NetId(1)); // leaves child dangling
        assert!(current.apply_delta(encode(&packet).as_slice()).is_err());
        packet.remove = vec![NetId(2), NetId(2)];
        assert!(current.apply_delta(encode(&packet).as_slice()).is_err());
        packet.remove.pop();
        packet.stream = 7;
        assert!(current.apply_delta(encode(&packet).as_slice()).is_err());
        packet.stream = 5;
        packet.base = Some(9);
        assert!(current.apply_delta(encode(&packet).as_slice()).is_err());
        packet.base = Some(10);
        let valid = encode(&packet);
        assert!(current.apply_delta(&valid[..valid.len() - 1]).is_err());
        assert!(current.apply_delta(&u32::MAX.to_le_bytes()[..]).is_err());
        assert_eq!(current, original);
        current.apply_delta(valid.as_slice())?;
        assert_eq!(current.tick(), 11);
        assert!(current.apply_delta(valid.as_slice()).is_err());
        assert!(StateFrame::capture(&w, 5, 13, |e| (e == c).then_some(0)).is_err());
        w.spawn((NetId(2),));
        assert!(StateFrame::capture(&w, 5, 14, |_| Some(0)).is_err());
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn dense_and_sparse_motion_validate_before_changing_existing_rows() -> io::Result<()> {
    let mut state = StateFrame::roots(1, 1, (1..=8).map(|n| (NetId(n), n)).collect())?;
    let mut full = vec![];
    state.write_to(&mut full, None)?;
    assert_eq!(StateFrame::<u64>::from_bytes(&full)?, state);
    full.push(0);
    assert!(StateFrame::<u64>::from_bytes(&full).is_err());
    for tick in 2..5 {
        let mut next = state.clone();
        next.tick = tick;
        for r in next.rows.values_mut() {
            if tick == 2 || (tick == 3 && r.id.0 % 2 == 0) {
                r.value *= 2;
            }
        }
        let mut bytes = vec![];
        next.write_to(&mut bytes, Some(&state))?;
        let before = state.clone();
        assert!(state.apply_delta_bytes(&bytes[..bytes.len() - 1]).is_err());
        assert_eq!(state, before);
        let mut packet = Packet::<u64>::framed(&bytes)?;
        if packet.put.len() >= 2 {
            let last = packet.put.len() - 1;
            packet.put[last].id = packet.put[0].id;
            assert!(state.commit(packet).is_err());
            assert_eq!(state, before);
            let mut packet = Packet::<u64>::framed(&bytes)?;
            packet.put[last].parent = Some(NetId(200));
            assert!(state.commit(packet).is_err());
            assert_eq!(state, before);
        }
        state.apply_delta_bytes(&bytes)?;
        assert_eq!(state, next);
        assert!(state.apply_delta_bytes(&bytes).is_err());
        assert_eq!(state, next);
    }
    Ok(())
}
