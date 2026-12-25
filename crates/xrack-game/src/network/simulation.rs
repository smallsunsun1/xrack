//! Tick-driven datagram transport for replayable client/server tests.
//! Each peer/direction owns a queue and a separate seed.
use super::snapshots::MAX_DATAGRAM;
use std::{collections::BTreeMap, io};

#[derive(Clone, Copy, Debug)]
pub struct LinkProfile {
    pub delay_ticks: u16,
    pub jitter_ticks: u16,
    pub loss_per_mille: u16,
    pub capacity: u16,
}

pub struct SimulatedLink {
    profile: LinkProfile,
    seed: u64,
    now: u64,
    sequence: u64,
    dropped: u64,
    queue: BTreeMap<(u64, u64), Vec<u8>>,
}
impl SimulatedLink {
    pub fn new(profile: LinkProfile, seed: u64) -> io::Result<Self> {
        if profile.loss_per_mille > 1000 || profile.capacity == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid simulated link profile",
            ));
        }
        Ok(Self {
            profile,
            seed,
            now: 0,
            sequence: 0,
            dropped: 0,
            queue: BTreeMap::new(),
        })
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    pub fn pending(&self) -> usize {
        self.queue.len()
    }
    fn draw(&mut self, range: u64) -> u64 {
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.seed >> 32) % range
    }
    /// A lost datagram was accepted by the transport. A full queue instead
    /// signals backpressure without consuming the next random sample.
    pub fn send(&mut self, packet: &[u8]) -> io::Result<()> {
        if packet.is_empty() || packet.len() > MAX_DATAGRAM {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if self.pending() >= usize::from(self.profile.capacity) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        if self.draw(1000) < u64::from(self.profile.loss_per_mille) {
            self.dropped += 1;
            return Ok(());
        }
        let jitter = self.draw(u64::from(self.profile.jitter_ticks) + 1);
        let due = self
            .now
            .saturating_add(u64::from(self.profile.delay_ticks) + jitter);
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| io::Error::other("Sequence exhausted"))?;
        self.queue.insert((due, self.sequence), packet.to_vec());
        Ok(())
    }
    pub fn advance(&mut self, tick: u64) -> io::Result<()> {
        if tick < self.now {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.now = tick;
        Ok(())
    }
    pub fn receive(&mut self) -> Option<Vec<u8>> {
        let (&(due, _), _) = self.queue.first_key_value()?;
        if due > self.now {
            return None;
        }
        self.queue.pop_first().map(|(_, v)| v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        network::snapshots::{Inbox, Motion, Outbox},
        replication::NetId,
    };
    fn trace(seed: u64) -> io::Result<(Vec<Vec<u8>>, u64)> {
        let mut link = SimulatedLink::new(
            LinkProfile {
                delay_ticks: 2,
                jitter_ticks: 5,
                loss_per_mille: 250,
                capacity: 10,
            },
            seed,
        )?;
        let mut tx = Outbox::new(7);
        let mut rx = Inbox::new(7);
        let mut trace = vec![];
        let mut last = 0.;
        for tick in 1..=108 {
            link.advance(tick)?;
            if tick <= 100 {
                tx.offer(
                    Motion {
                        id: NetId(1),
                        tick,
                        position: [tick as f32; 3],
                        velocity: [0.; 3],
                    },
                    1,
                )?;
                tx.try_send(MAX_DATAGRAM, |p| link.send(p))?;
            }
            while let Some(bytes) = link.receive() {
                assert!(tick >= 3);
                rx.apply(&bytes, 1..=tick, |id| id == NetId(1))?;
                let x = rx.sample(NetId(1), tick, 0., 0).unwrap()[0];
                assert!(x >= last);
                last = x;
                trace.push(bytes);
            }
        }
        assert!(link.advance(10).is_err());
        assert!(link.dropped() > 0 && link.dropped() < 100);
        assert_eq!(link.dropped() + trace.len() as u64, 100);
        rx.reset_stream(8);
        assert!(rx.apply(&trace[0], 1..=108, |_| true).is_err());
        assert!(rx.sample(NetId(1), 108, 0., 0).is_none());
        Ok((trace, link.dropped()))
    }
    #[test]
    fn impaired_peers_are_reproducible_and_ignore_prior_streams() -> io::Result<()> {
        assert_eq!(trace(1)?, trace(1)?);
        assert_ne!(trace(1)?, trace(2)?);
        Ok(())
    }
    #[test]
    fn rejected_browser_send_preserves_snapshot() -> io::Result<()> {
        let mut tx = Outbox::new(1);
        tx.offer(
            Motion {
                id: NetId(1),
                tick: 1,
                position: [0.; 3],
                velocity: [0.; 3],
            },
            1,
        )?;
        let mut retry = vec![];
        assert!(
            tx.try_send(MAX_DATAGRAM, |p| {
                retry = p.to_vec();
                Err(io::ErrorKind::WouldBlock.into())
            })
            .is_err()
        );
        assert!(!retry.is_empty());
        assert_eq!(tx.drain(MAX_DATAGRAM), retry);
        Ok(())
    }
}
