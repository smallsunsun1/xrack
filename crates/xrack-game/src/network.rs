//! Transport independent server and client prediction for fixed step games.
//! Peer identities are assigned by the host, never read from an input packet.
#[cfg(not(target_arch = "wasm32"))]
pub mod snapshots;
use crate::{
    GameApp, GameError, GameHost,
    replication::{NetId, StateFrame},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
};
use xrack_ecs::{Entity, Resource, World};

pub struct Inputs<I> {
    pub tick: u64,
    pub values: BTreeMap<NetId, I>,
}
impl<I: Send + Sync + 'static> Resource for Inputs<I> {}

#[derive(Debug, PartialEq, Eq)]
pub enum SubmitError {
    UnknownPeer,
    WrongStream,
    TooLate,
    TooEarly,
    Duplicate,
}

/// The game chooses the content of one input per player per tick. Missing
/// inputs are absent, allowing systems to apply their own idle policy.
pub struct AuthoritativeServer<I, H = ()> {
    app: GameApp<H>,
    stream: u64,
    horizon: u16,
    peers: BTreeSet<NetId>,
    queue: BTreeMap<u64, BTreeMap<NetId, I>>,
    failed: bool,
}
impl<I: Send + Sync + 'static, H: GameHost> AuthoritativeServer<I, H> {
    pub fn new(app: GameApp<H>, stream: u64, horizon: u16) -> Self {
        Self {
            app,
            stream,
            horizon: horizon.max(1),
            peers: BTreeSet::new(),
            queue: BTreeMap::new(),
            failed: false,
        }
    }
    pub fn join(&mut self, id: NetId) -> bool {
        self.peers.insert(id)
    }
    pub fn leave(&mut self, id: NetId) -> bool {
        for inputs in self.queue.values_mut() {
            inputs.remove(&id);
        }
        self.peers.remove(&id)
    }
    pub fn tick(&self) -> u64 {
        self.app.time().tick
    }
    pub fn submit(
        &mut self,
        peer: NetId,
        stream: u64,
        tick: u64,
        input: I,
    ) -> Result<(), SubmitError> {
        if !self.peers.contains(&peer) {
            return Err(SubmitError::UnknownPeer);
        }
        if stream != self.stream {
            return Err(SubmitError::WrongStream);
        }
        if tick <= self.tick() {
            return Err(SubmitError::TooLate);
        }
        if tick - self.tick() > u64::from(self.horizon) {
            return Err(SubmitError::TooEarly);
        }
        let std::collections::btree_map::Entry::Vacant(slot) =
            self.queue.entry(tick).or_default().entry(peer)
        else {
            return Err(SubmitError::Duplicate);
        };
        slot.insert(input);
        Ok(())
    }
    /// Failed host steps may have partially mutated the simulation. Never
    /// publish that state or retry it as if it were a fresh tick.
    pub fn step(&mut self) -> Result<(), GameError> {
        if self.failed {
            return Err(GameError::Host("restart the failed stream".into()));
        }
        self.app.schedule.validate()?;
        let tick = self
            .tick()
            .checked_add(1)
            .ok_or_else(|| GameError::Host("clock exhausted".into()))?;
        let values = self.queue.remove(&tick).unwrap_or_default();
        self.app.world.insert_resource(Inputs { tick, values });
        if let Err(e) = self.app.step() {
            self.failed = true;
            return Err(e);
        }
        Ok(())
    }
    pub fn snapshot<T>(
        &self,
        mut project: impl FnMut(&World, Entity) -> Option<T>,
    ) -> io::Result<StateFrame<T>> {
        if self.failed {
            return Err(io::Error::other("failed simulation"));
        }
        let world = &self.app.world;
        StateFrame::capture(world, self.stream, self.tick(), |id| project(world, id))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Correction {
    Confirmed,
    Replayed(usize),
}
#[derive(Debug, PartialEq, Eq)]
pub enum PredictionError {
    WrongStream,
    Stale,
    Future,
    MissingEntity,
    HistoryExpired,
    ClockExhausted,
}

struct Sample<S, I> {
    tick: u64,
    state: S,
    input: I,
}
/// Keep bounded snapshots of game-selected state. Replay functions must be
/// pure simulation steps, without emitting audio, achievements or network I/O.
pub struct Prediction<S, I> {
    stream: u64,
    id: NetId,
    confirmed: u64,
    base: S,
    samples: VecDeque<Sample<S, I>>,
    limit: usize,
}
impl<S: Clone + PartialEq, I> Prediction<S, I> {
    /// Initialize or explicitly resynchronize from a complete authoritative state.
    pub fn new(frame: &StateFrame<S>, id: NetId, limit: usize) -> Result<Self, PredictionError> {
        let base = frame.get(id).ok_or(PredictionError::MissingEntity)?.clone();
        Ok(Self {
            stream: frame.stream(),
            id,
            confirmed: frame.tick(),
            base,
            samples: VecDeque::new(),
            limit: limit.max(1),
        })
    }
    pub fn tick(&self) -> u64 {
        self.samples.back().map_or(self.confirmed, |s| s.tick)
    }
    pub fn state(&self) -> &S {
        self.samples.back().map_or(&self.base, |s| &s.state)
    }
    pub fn predict(
        &mut self,
        input: I,
        simulate: impl FnOnce(&S, &I, u64) -> S,
    ) -> Result<u64, PredictionError> {
        let tick = self
            .tick()
            .checked_add(1)
            .ok_or(PredictionError::ClockExhausted)?;
        let state = simulate(self.state(), &input, tick);
        if self.samples.len() == self.limit {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample { tick, state, input });
        Ok(tick)
    }
    pub fn reconcile(
        &mut self,
        frame: &StateFrame<S>,
        mut simulate: impl FnMut(&S, &I, u64) -> S,
    ) -> Result<Correction, PredictionError> {
        if frame.stream() != self.stream {
            return Err(PredictionError::WrongStream);
        }
        let tick = frame.tick();
        if tick <= self.confirmed {
            return Err(PredictionError::Stale);
        }
        if tick > self.tick() {
            return Err(PredictionError::Future);
        }
        let authoritative = frame.get(self.id).ok_or(PredictionError::MissingEntity)?;
        let idx = self
            .samples
            .iter()
            .position(|s| s.tick == tick)
            .ok_or(PredictionError::HistoryExpired)?;
        let matched = self.samples[idx].state == *authoritative;
        self.samples.drain(..=idx);
        self.confirmed = tick;
        self.base = authoritative.clone();
        if matched {
            return Ok(Correction::Confirmed);
        }
        let mut previous = &self.base;
        for sample in &mut self.samples {
            sample.state = simulate(previous, &sample.input, sample.tick);
            previous = &sample.state;
        }
        Ok(Correction::Replayed(self.samples.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(xrack_ecs::Component)]
    struct Position(i32);
    fn snapshot(server: &AuthoritativeServer<i32>) -> StateFrame<i32> {
        server
            .snapshot(|w, e| Some(w.get::<Position>(e)?.0))
            .unwrap()
    }
    #[test]
    fn two_players_correct_over_loopback() -> io::Result<()> {
        use std::net::{TcpListener, TcpStream};
        use std::time::Duration;
        let mut app = GameApp::new(Duration::from_millis(20)).unwrap();
        let entity = app.world.spawn((NetId(1), Position(0)));
        app.schedule.add("move", &[], move |w, _| {
            let frame = w.resource::<Inputs<i32>>().unwrap();
            let input = frame.values.values().fold(0, |n, v| n * 10 + v);
            w.get_mut::<Position>(entity).unwrap().0 += input;
        });
        let mut server = AuthoritativeServer::new(app, 6, 3);
        let (a, b) = (NetId(1), NetId(2));
        server.join(a);
        server.join(b);
        let initial = snapshot(&server);
        let mut client = Prediction::new(&initial, a, 3).unwrap();
        let mut short = Prediction::new(&initial, a, 1).unwrap();
        let simulate = |p: &i32, i: &i32, _: u64| p + i;
        for i in [1, 2, 3] {
            client.predict(i, simulate).unwrap();
            short.predict(i, simulate).unwrap();
        }
        assert_eq!(server.submit(b, 6, 4, 9), Err(SubmitError::TooEarly));
        server.submit(b, 6, 1, 4).unwrap();
        server.submit(a, 6, 1, 1).unwrap();
        assert_eq!(server.submit(a, 6, 1, 7), Err(SubmitError::Duplicate));
        server.step().unwrap();
        let frame = snapshot(&server);
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let mut outbound = TcpStream::connect(listener.local_addr()?)?;
        let (mut inbound, _) = listener.accept()?;
        inbound.set_read_timeout(Some(Duration::from_secs(3)))?;
        initial.write_to(&mut outbound, None)?;
        frame.write_to(&mut outbound, Some(&initial))?;
        let mut received = StateFrame::<i32>::read_from(&mut inbound)?;
        received.apply_delta(&mut inbound)?;
        assert_eq!(
            short.reconcile(&received, simulate),
            Err(PredictionError::HistoryExpired)
        );
        assert_eq!(short.state(), &6);
        assert_eq!(
            client.reconcile(&received, simulate),
            Ok(Correction::Replayed(2))
        );
        assert_eq!(client.state(), &19);
        assert_eq!(
            client.reconcile(&received, simulate),
            Err(PredictionError::Stale)
        );
        assert_eq!(server.submit(a, 6, 1, 3), Err(SubmitError::TooLate));
        server.submit(b, 6, 2, 4).unwrap();
        server.leave(b);
        assert_eq!(server.submit(b, 6, 2, 1), Err(SubmitError::UnknownPeer));
        for i in 2..=3 {
            server.submit(a, 6, i, i as i32).unwrap();
            server.step().unwrap();
        }
        let last = snapshot(&server);
        assert_eq!(client.reconcile(&last, simulate), Ok(Correction::Confirmed));
        assert_eq!(Some(client.state()), last.get(a));
        Ok(())
    }
}

/// A bounded journal for deterministic simulations. S::clone must produce
/// an independent checkpoint, including remapping world-local entity handles.
/// The transport provides one ordered stream to this journal.
pub struct VerifiedSteps<S, C> {
    checkpoint: S,
    entries: Vec<(u64, C)>,
    capacity: usize,
    repairs: u64,
}
impl<S: Clone, C> VerifiedSteps<S, C> {
    pub fn new(initial: &S, capacity: usize) -> Self {
        Self {
            checkpoint: initial.clone(),
            entries: Vec::new(),
            capacity: capacity.max(1),
            repairs: 0,
        }
    }
    pub fn repairs(&self) -> u64 {
        self.repairs
    }
    /// Advance without cloning on the common path. On mismatch, check every
    /// historical digest and retry once from the last verified boundary.
    /// A second mismatch is terminal. The caller must stop or resynchronize.
    pub fn confirm(
        &mut self,
        live: &mut S,
        digest: u64,
        commands: C,
        mut simulate: impl FnMut(&mut S, &C) -> u64,
    ) -> io::Result<()> {
        if simulate(live, &commands) != digest {
            let mut recovered = self.checkpoint.clone();
            for (expected, input) in &self.entries {
                if simulate(&mut recovered, input) != *expected {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "checkpoint replay diverged",
                    ));
                }
            }
            let mut candidate = recovered.clone();
            if simulate(&mut candidate, &commands) != digest {
                *live = recovered;
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "authoritative digest mismatch after replay",
                ));
            }
            *live = candidate;
            self.repairs = self.repairs.saturating_add(1);
        }
        self.entries.push((digest, commands));
        if self.entries.len() >= self.capacity {
            self.checkpoint = live.clone();
            self.entries.clear();
        }
        Ok(())
    }
}

#[test]
fn journal_repairs_drift_and_rejects_bad_authority() -> io::Result<()> {
    let mut value = 0u64;
    let mut journal = VerifiedSteps::new(&value, 3);
    let simulate = |n: &mut u64, input: &u64| {
        *n += input;
        *n
    };
    for n in 1..=7 {
        journal.confirm(&mut value, n, 1, simulate)?;
    }
    assert_eq!(journal.entries.len(), 1);
    value = 123;
    journal.confirm(&mut value, 8, 1, simulate)?;
    assert_eq!(value, 8);
    assert_eq!(journal.repairs(), 1);
    assert!(journal.confirm(&mut value, 11, 1, simulate).is_err());
    assert_eq!(value, 8);
    assert_eq!(journal.repairs(), 1);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub mod room;
