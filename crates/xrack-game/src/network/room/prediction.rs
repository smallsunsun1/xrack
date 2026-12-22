//! Local prediction bound to a live room. The server assigns both the player
//! identity and stream. Reconnection drops obsolete speculative inputs before
//! accepting a fresh baseline. No input with unknown acceptance is resent.
use super::*;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PredictionStats {
    pub baselines: u64,
    pub accepted_frames: u64,
    pub submitted: u64,
    pub refusals: u64,
    pub corrections: u64,
    pub replayed: u64,
    pub previous_stream_dropped: usize,
    pub pending: usize,
}
enum Link<S> {
    Direct(RoomClient<S>),
    Routed(FailoverClient<S>),
}
impl<S: DeserializeOwned> Link<S> {
    fn room(&self) -> Option<&RoomClient<S>> {
        match self {
            Self::Direct(client) => Some(client),
            Self::Routed(client) => client.room(),
        }
    }
    fn take_rejection(&mut self) -> Option<(u64, String)> {
        match self {
            Self::Direct(c) => c.rejection(),
            Self::Routed(c) => c.rejection(),
        }
    }
    fn send(&mut self, tick: u64, input: &impl Serialize) -> io::Result<()> {
        match self {
            Self::Direct(c) => c.submit(tick, input),
            Self::Routed(c) => c.submit(tick, input),
        }
    }
}
/// The pure callback simulates one tick. A missing input represents an idle
/// tick in the lead window or an input refused by the server.
pub struct PredictiveClient<S, I, F> {
    link: Link<S>,
    local: Option<Prediction<S, Option<I>>>,
    step: F,
    lead: u16,
    stats: PredictionStats,
    rejected: VecDeque<(u64, String)>,
    previous: BTreeMap<NetId, S>,
    current: BTreeMap<NetId, S>,
    watched: BTreeSet<NetId>,
}
impl<S, I, F> PredictiveClient<S, I, F>
where
    S: Clone + PartialEq + DeserializeOwned,
    I: Serialize,
    F: Fn(&S, Option<&I>, u64) -> S,
{
    pub fn direct(client: RoomClient<S>, lead: u16, step: F) -> io::Result<Self> {
        Self::new(Link::Direct(client), lead, step)
    }
    pub fn routed(client: FailoverClient<S>, lead: u16, step: F) -> io::Result<Self> {
        Self::new(Link::Routed(client), lead, step)
    }
    fn new(link: Link<S>, lead: u16, step: F) -> io::Result<Self> {
        if lead == 0 {
            return Err(invalid("Input lead must be positive"));
        }
        let mut state = Self {
            link,
            local: None,
            step,
            lead,
            stats: Default::default(),
            rejected: Default::default(),
            previous: Default::default(),
            current: Default::default(),
            watched: Default::default(),
        };
        state.accept(false)?;
        Ok(state)
    }
    pub fn state(&self) -> Option<&S> {
        self.local.as_ref().map(Prediction::state)
    }
    pub fn tick(&self) -> Option<u64> {
        self.local.as_ref().map(Prediction::tick)
    }
    pub fn id(&self) -> Option<NetId> {
        self.local.as_ref().map(|p| p.id)
    }
    pub fn authoritative(&self) -> Option<&StateFrame<S>> {
        self.link.room()?.state()
    }
    /// Active endpoint for a routed connection. A direct connection has no route table.
    pub fn routed_address(&self) -> Option<SocketAddr> {
        match &self.link {
            Link::Direct(_) => None,
            Link::Routed(client) => client.address(),
        }
    }
    pub fn stats(&self) -> PredictionStats {
        PredictionStats {
            pending: self.local.as_ref().map_or(0, |p| {
                p.samples.iter().filter(|s| s.input.is_some()).count()
            }),
            ..self.stats
        }
    }
    pub fn rejection(&mut self) -> Option<(u64, String)> {
        self.rejected.pop_front()
    }
    pub fn set_lead(&mut self, lead: u16) -> io::Result<()> {
        if lead == 0
            || self
                .link
                .room()
                .and_then(|r| r.hello)
                .is_some_and(|h| lead > h.3)
        {
            return Err(invalid("Input lead exceeds the advertised room window"));
        }
        self.lead = lead;
        Ok(())
    }
    /// Only retain render history for explicitly watched peers. A peer that
    /// leaves relevance cannot be drawn from stale interpolation history.
    pub fn watch(&mut self, id: NetId, enabled: bool) {
        if enabled {
            self.watched.insert(id);
        } else {
            self.watched.remove(&id);
            self.previous.remove(&id);
            self.current.remove(&id);
        }
    }
    pub fn sample_peer(
        &self,
        id: NetId,
        alpha: f64,
        mix: impl FnOnce(&S, &S, f64) -> S,
    ) -> Option<S> {
        if !alpha.is_finite() {
            return None;
        }
        let current = self.current.get(&id)?;
        Some(mix(
            self.previous.get(&id).unwrap_or(current),
            current,
            alpha.clamp(0., 1.),
        ))
    }
    pub fn submit(&mut self, input: I) -> io::Result<u64> {
        let run = self.local.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        let horizon = self
            .link
            .room()
            .and_then(|r| r.hello)
            .ok_or(io::ErrorKind::NotConnected)?
            .3;
        let tick = run
            .confirmed
            .checked_add(u64::from(self.lead))
            .and_then(|next| run.tick().checked_add(1).map(|t| t.max(next)))
            .ok_or_else(|| invalid("Room clock overflow"))?;
        if tick - run.confirmed > u64::from(horizon) {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Waiting for authoritative progress",
            ));
        }
        // Never predict a command which did not fit the transport queue.
        self.link.send(tick, &input)?;
        let step = &self.step;
        while run.tick() + 1 < tick {
            run.predict(None, |s, _, n| step(s, None, n))
                .map_err(|_| invalid("Room clock overflow"))?;
        }
        run.predict(Some(input), |s, v, n| step(s, v.as_ref(), n))
            .map_err(|_| invalid("Room clock overflow"))?;
        self.stats.submitted += 1;
        Ok(tick)
    }
    fn reset(&mut self) {
        self.stats.previous_stream_dropped = self.stats().pending;
        self.local = None;
        self.current.clear();
        self.previous.clear();
        self.rejected.clear();
    }
    fn refuse(&mut self, tick: u64, reason: String) {
        if self.rejected.len() == 64 {
            self.rejected.pop_front();
        }
        self.rejected.push_back((tick, reason));
        self.stats.refusals += 1;
        let Some(run) = &mut self.local else { return };
        let Some(index) = run.samples.iter().position(|s| s.tick == tick) else {
            return;
        };
        if run.samples[index].input.take().is_none() {
            return;
        }
        let mut last = if index > 0 {
            run.samples[index - 1].state.clone()
        } else {
            run.base.clone()
        };
        for sample in run.samples.iter_mut().skip(index) {
            sample.state = (self.step)(&last, sample.input.as_ref(), sample.tick);
            last = sample.state.clone();
            self.stats.replayed += 1;
        }
        self.stats.corrections += 1;
    }
    fn accept(&mut self, changed: bool) -> io::Result<()> {
        if changed {
            self.reset()
        }
        while let Some((tick, reason)) = self.link.take_rejection() {
            self.refuse(tick, reason);
        }
        let Some(room) = self.link.room() else {
            self.reset();
            return Ok(());
        };
        let (Some((id, _, _, horizon)), Some(frame)) = (room.hello, room.state()) else {
            return Ok(());
        };
        if frame.get(id).is_none() {
            self.reset();
            return Ok(());
        }
        if self.lead > horizon {
            return Err(invalid("Input lead exceeds the advertised room window"));
        }
        let mut reset = true;
        if let Some(run) = &mut self.local
            && run.id == id
            && frame.stream() == run.stream
        {
            let step = &self.step;
            match run.reconcile(frame, |s, i, n| step(s, i.as_ref(), n)) {
                Ok(Correction::Confirmed) => {
                    reset = false;
                }
                Ok(Correction::Replayed(n)) => {
                    self.stats.corrections += 1;
                    self.stats.replayed += n as u64;
                    reset = false;
                }
                Err(PredictionError::Stale) => return Ok(()),
                Err(PredictionError::Future) => {
                    // The server also ticks while this player is idle.
                    run.base = frame
                        .get(id)
                        .ok_or_else(|| invalid("Missing confirmed actor"))?
                        .clone();
                    run.confirmed = frame.tick();
                    run.samples.clear();
                    reset = false;
                }
                Err(_) => {}
            }
        }
        if reset {
            self.current.clear();
            self.previous.clear();
            self.local = Some(
                Prediction::new(frame, id, usize::from(horizon))
                    .map_err(|_| invalid("Invalid room baseline"))?,
            );
            self.stats.baselines += 1;
        }
        std::mem::swap(&mut self.previous, &mut self.current);
        self.current.clear();
        for &id in &self.watched {
            if let Some(v) = frame.get(id) {
                self.current.insert(id, v.clone());
            }
        }
        self.stats.accepted_frames += 1;
        Ok(())
    }
    pub async fn poll(&mut self) -> io::Result<RoomUpdate> {
        let event = match &mut self.link {
            Link::Direct(client) => client.poll().map(RoomUpdate::Frames),
            Link::Routed(client) => client.poll().await,
        };
        self.handle(event)
    }
    /// Decide room ownership exclusively from the confirmed position.
    /// A speculative crossing must not release a valid region lease.
    pub async fn route(
        &mut self,
        routes: &RoomRoutes,
        position: impl FnOnce(&S) -> [i64; 2],
    ) -> io::Result<Option<RoomUpdate>> {
        let Link::Routed(client) = &mut self.link else {
            return Err(invalid("Migration requires room routes"));
        };
        match client.route(routes, position).await {
            Ok(None) => Ok(None),
            Ok(Some(update)) => self.handle(Ok(update)).map(Some),
            Err(error) => {
                if client.address().is_none() {
                    self.reset();
                }
                Err(error)
            }
        }
    }
    pub async fn migrate(&mut self, destination: SocketAddr) -> io::Result<RoomUpdate> {
        let Link::Routed(client) = &mut self.link else {
            return Err(invalid("Migration requires room routes"));
        };
        let event = client.migrate(destination).await;
        if event.is_err() && client.address().is_some() {
            return event;
        }
        self.handle(event)
    }
    fn handle(&mut self, event: io::Result<RoomUpdate>) -> io::Result<RoomUpdate> {
        let Ok(update) = event else {
            self.reset();
            return event;
        };
        self.accept(matches!(update, RoomUpdate::Reconnected { .. }))?;
        Ok(update)
    }
    /// End the previous connection and wait for a new server-owned identity.
    pub fn replace(&mut self, new: RoomClient<S>) -> io::Result<()> {
        self.reset();
        self.link = Link::Direct(new);
        self.accept(false)
    }
}

#[cfg(test)]
#[test]
fn invalid_input_and_reconnect_rebase_without_resending_commands() -> io::Result<()> {
    use std::time::Duration;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut server =
                motion_room("127.0.0.1:0".parse().unwrap(), 4, Duration::from_millis(20)).await?;
            let connect = |addr| RoomClient::<Position>::connect(addr);
            let step = |p: &Position, action: Option<&[i16; 2]>, _: u64| {
                let d = action.copied().unwrap_or_default();
                Position([p.0[0] + i64::from(d[0]), p.0[1] + i64::from(d[1])])
            };
            let mut a = PredictiveClient::direct(connect(server.address()?).await?, 4, step)?;
            let mut b = PredictiveClient::direct(connect(server.address()?).await?, 4, step)?;
            let pause = || tokio::time::sleep(Duration::from_millis(2));
            for _ in 0..100 {
                step_motion(&mut server)?;
                pause().await;
                a.poll().await?;
                b.poll().await?;
                if a.state().is_some() && b.state().is_some() {
                    break;
                }
            }
            let own = a.id().unwrap();
            let peer = b.id().unwrap();
            a.watch(peer, true);
            assert!(a.set_lead(u16::MAX).is_err());
            let refused = a.submit([5, 0])?;
            let ok = a.submit([1, 0])?;
            b.submit([0, 1])?;
            assert_eq!(a.state(), Some(&Position([6, 0])));
            for _ in 0..20 {
                step_motion(&mut server)?;
                pause().await;
                a.poll().await?;
                b.poll().await?;
                if a.stats().refusals > 0 && server.tick() < ok {
                    assert_eq!(a.state(), Some(&Position([1, 0])));
                }
                if a.authoritative().is_some_and(|s| s.tick() > ok) {
                    break;
                }
            }
            assert_eq!(a.rejection(), Some((refused, "invalid input".into())));
            assert_eq!(a.authoritative().unwrap().get(own), a.state());
            assert_eq!(a.state(), Some(&Position([1, 0])));
            assert_eq!(
                a.sample_peer(peer, 1., |_, v, _| *v),
                Some(Position([0, 1]))
            );
            assert_eq!(a.stats().pending, 0);
            a.submit([1, 0])?;
            a.replace(connect(server.address()?).await?)?;
            assert_eq!(a.stats().previous_stream_dropped, 1);
            assert!(a.state().is_none() && a.sample_peer(peer, 0., |p, _, _| *p).is_none());
            for _ in 0..30 {
                step_motion(&mut server)?;
                pause().await;
                a.poll().await?;
                b.poll().await?;
                if a.state().is_some() {
                    break;
                }
            }
            assert_ne!(a.id(), Some(own));
            assert_eq!(a.state(), Some(&Position::default()));
            assert_eq!(a.stats().baselines, 2);
            assert_eq!(a.stats().submitted, 3);
            Ok(())
        })
}
