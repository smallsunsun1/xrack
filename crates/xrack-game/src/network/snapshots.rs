//! Unreliable motion supplements the reliable room baseline. Objects must
//! already be authorized by the caller. The raw socket adapter is for trusted
//! links and loopback tests. Use a protected datagram carrier on public links.
use super::NetId;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use tokio::net::UdpSocket;

pub const MAX_DATAGRAM: usize = 1200;
const HEADER: usize = 12;
const RECORD: usize = 40;
const MAX_TRACKS: usize = 65536;
fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid snapshot datagram")
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub id: NetId,
    pub tick: u64,
    pub position: [f32; 3],
    /// Units per fixed simulation tick.
    pub velocity: [f32; 3],
}
impl Motion {
    fn check(&self) -> io::Result<()> {
        if self.id.0 == 0
            || self
                .position
                .into_iter()
                .chain(self.velocity)
                .any(|v| !v.is_finite() || v.abs() > 1e12)
        {
            return Err(bad());
        }
        Ok(())
    }
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Report {
    pub accepted: usize,
    pub stale: usize,
    pub ignored: usize,
    pub bytes: usize,
}

pub struct Outbox {
    stream: u64,
    pending: BTreeMap<NetId, (Motion, u8, u64)>,
    clock: u64,
}
impl Outbox {
    pub fn new(stream: u64) -> Self {
        Self {
            stream,
            pending: Default::default(),
            clock: 0,
        }
    }
    /// Replacing a pending update preserves its age. Each send opportunity
    /// adds one priority point, preventing starvation under a tight budget.
    pub fn offer(&mut self, pose: Motion, priority: u8) -> io::Result<bool> {
        pose.check()?;
        if let Some((value, rank, _)) = self.pending.get_mut(&pose.id) {
            if value.tick >= pose.tick {
                return Ok(false);
            }
            *value = pose;
            *rank = priority;
        } else {
            if self.pending.len() >= MAX_TRACKS {
                return Err(bad());
            }
            self.pending.insert(pose.id, (pose, priority, self.clock));
        }
        Ok(true)
    }
    pub fn retain(&mut self, mut relevant: impl FnMut(NetId) -> bool) {
        self.pending.retain(|&id, _| relevant(id));
    }
    fn build(&self, budget: usize) -> (Vec<u8>, Vec<NetId>) {
        let max = budget.min(MAX_DATAGRAM).saturating_sub(HEADER) / RECORD;
        if max == 0 || self.pending.is_empty() {
            return Default::default();
        }
        // Limit sorting memory to one datagram.
        let mut chosen = BTreeSet::new();
        for (&id, (_, priority, first)) in &self.pending {
            let score = (self.clock - first).saturating_add(u64::from(*priority));
            chosen.insert((score, std::cmp::Reverse(id)));
            if chosen.len() > max {
                chosen.pop_first();
            }
        }
        let mut bytes = b"XRP1".to_vec();
        bytes.extend(self.stream.to_le_bytes());
        let mut ids = Vec::new();
        for (_, std::cmp::Reverse(id)) in chosen.into_iter().rev() {
            let (v, _, _) = self.pending[&id];
            bytes.extend(id.0.to_le_bytes());
            bytes.extend(v.tick.to_le_bytes());
            for x in v.position.into_iter().chain(v.velocity) {
                bytes.extend(x.to_le_bytes());
            }
            ids.push(id);
        }
        (bytes, ids)
    }
    fn sent(&mut self, ids: &[NetId]) {
        if !ids.is_empty() {
            self.clock = self.clock.saturating_add(1);
        }
        for id in ids {
            self.pending.remove(id);
        }
    }
    pub fn drain(&mut self, budget: usize) -> Vec<u8> {
        let (v, ids) = self.build(budget);
        self.sent(&ids);
        v
    }
    pub async fn send(&mut self, socket: &UdpSocket, budget: usize) -> io::Result<usize> {
        let (bytes, ids) = self.build(budget);
        if bytes.is_empty() {
            return Ok(0);
        }
        let sent = socket.send(&bytes).await?;
        if sent != bytes.len() {
            return Err(bad());
        }
        self.sent(&ids);
        Ok(sent)
    }
}

pub struct Inbox {
    stream: u64,
    tracks: BTreeMap<NetId, (Motion, Motion)>,
}
impl Inbox {
    pub fn new(stream: u64) -> Self {
        Self {
            stream,
            tracks: Default::default(),
        }
    }
    pub fn retain(&mut self, mut relevant: impl FnMut(NetId) -> bool) {
        self.tracks.retain(|&id, _| relevant(id));
    }
    pub async fn receive(
        &mut self,
        socket: &UdpSocket,
        valid: std::ops::RangeInclusive<u64>,
        allow: impl Fn(NetId) -> bool,
    ) -> io::Result<Report> {
        socket.peer_addr()?;
        let mut data = [0u8; MAX_DATAGRAM + 1];
        let n = socket.recv(&mut data).await?;
        self.apply(&data[..n], valid, allow)
    }
    pub fn apply(
        &mut self,
        bytes: &[u8],
        valid: std::ops::RangeInclusive<u64>,
        allow: impl Fn(NetId) -> bool,
    ) -> io::Result<Report> {
        if bytes.len() > MAX_DATAGRAM
            || bytes.len() <= HEADER
            || !(bytes.len() - HEADER).is_multiple_of(RECORD)
            || &bytes[..4] != b"XRP1"
            || bytes[4..12] != self.stream.to_le_bytes()
        {
            return Err(bad());
        }
        let mut report = Report {
            bytes: bytes.len(),
            ..Report::default()
        };
        let mut seen = BTreeSet::new();
        let mut changes = Vec::new();
        let mut added = 0;
        for raw in bytes[HEADER..].as_chunks::<RECORD>().0 {
            let num = |i| f32::from_le_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]);
            let pose = Motion {
                id: NetId(u64::from_le_bytes(raw[..8].try_into().map_err(|_| bad())?)),
                tick: u64::from_le_bytes(raw[8..16].try_into().map_err(|_| bad())?),
                position: std::array::from_fn(|i| num(16 + 4 * i)),
                velocity: std::array::from_fn(|i| num(28 + 4 * i)),
            };
            pose.check()?;
            if !seen.insert(pose.id) {
                return Err(bad());
            }
            if !valid.contains(&pose.tick) || !allow(pose.id) {
                report.ignored += 1;
                continue;
            }
            if let Some((_, old)) = self.tracks.get(&pose.id) {
                if old.tick >= pose.tick {
                    report.stale += 1;
                    continue;
                }
                changes.push((*old, pose));
            } else {
                changes.push((pose, pose));
                added += 1;
            }
        }
        if self.tracks.len() + added > MAX_TRACKS {
            return Err(bad());
        }
        report.accepted = changes.len();
        for (a, b) in changes {
            self.tracks.insert(b.id, (a, b));
        }
        Ok(report)
    }
    /// Interpolate late arrivals and freeze after a bounded prediction window.
    pub fn sample(&self, id: NetId, tick: u64, fraction: f32, ahead: u8) -> Option<[f32; 3]> {
        if !(0.0..=1.).contains(&fraction) {
            return None;
        }
        let (a, b) = self.tracks.get(&id)?;
        if tick >= b.tick {
            let ticks = ((tick - b.tick) as f32 + fraction).min(f32::from(ahead));
            return Some(std::array::from_fn(|i| {
                b.position[i] + b.velocity[i] * ticks
            }));
        }
        if tick < a.tick {
            return Some(a.position);
        }
        let t = ((tick - a.tick) as f32 + fraction) / (b.tick - a.tick) as f32;
        Some(std::array::from_fn(|i| {
            a.position[i] + t * (b.position[i] - a.position[i])
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pose(id: u64, tick: u64) -> Motion {
        Motion {
            id: NetId(id),
            tick,
            position: [tick as f32; 3],
            velocity: [1.; 3],
        }
    }
    #[test]
    fn datagrams_are_atomic_and_do_not_rewind() {
        let mut tx = Outbox::new(9);
        let mut rx = Inbox::new(9);
        for i in 1..=3 {
            tx.offer(pose(i, 10), i as u8).unwrap();
        }
        let early = tx.drain(HEADER + RECORD);
        assert_eq!(rx.apply(&early, 1..=10, |_| true).unwrap().accepted, 1);
        assert!(rx.sample(NetId(3), 10, 0., 0).is_some());
        tx.offer(pose(3, 16), 3).unwrap();
        let newer = tx.drain(MAX_DATAGRAM);
        assert!(
            rx.apply(&newer[..newer.len() - 1], 1..=16, |_| true)
                .is_err()
        );
        assert_eq!(rx.sample(NetId(3), 20, 0., 0), Some([10.; 3]));
        assert_eq!(
            rx.apply(&newer, 1..=16, |id| id != NetId(1))
                .unwrap()
                .ignored,
            1
        );
        assert_eq!(rx.apply(&early, 1..=16, |_| true).unwrap().stale, 1);
        assert_eq!(rx.sample(NetId(3), 13, 0., 2), Some([13.; 3]));
        assert_eq!(rx.sample(NetId(3), 21, 0., 2), Some([18.; 3]));
    }
    #[test]
    fn localhost_udp() -> io::Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let a = UdpSocket::bind("127.0.0.1:0").await?;
                let b = UdpSocket::bind("127.0.0.1:0").await?;
                a.connect(b.local_addr()?).await?;
                b.connect(a.local_addr()?).await?;
                let mut tx = Outbox::new(2);
                tx.offer(pose(1, 6), 0)?;
                tx.send(&a, 1200).await?;
                let mut rx = Inbox::new(2);
                let report = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    rx.receive(&b, 2..=7, |_| true),
                )
                .await??;
                assert_eq!(report.accepted, 1);
                Ok(())
            })
    }
}
