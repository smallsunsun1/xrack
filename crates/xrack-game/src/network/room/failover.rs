//! Client-side recovery from an unavailable room. The previous transport,
//! delta base, pending inputs and server clock are discarded together.
use super::*;
use crate::transport::Identity;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomUpdate {
    Frames(usize),
    /// A validated full baseline is available. Reschedule future input from
    /// its tick. Never replay a command whose acceptance is unknown.
    Reconnected {
        previous: SocketAddr,
        current: SocketAddr,
    },
}

/// Authoritative XZ coordinates. The upper edge is exclusive, so adjacent
/// regions can share a boundary without assigning a player twice.
#[derive(Clone, Copy, Debug)]
pub struct RoomRegion {
    pub low: [i64; 2],
    pub high: [i64; 2],
    pub address: SocketAddr,
}
pub struct RoomRoutes {
    regions: Vec<RoomRegion>,
    margin: i64,
}
impl RoomRoutes {
    pub fn new(regions: Vec<RoomRegion>, margin: i64) -> io::Result<Self> {
        if regions.is_empty() || regions.len() > 1024 || margin < 0 {
            return Err(invalid("invalid room map"));
        }
        for (i, a) in regions.iter().enumerate() {
            if (0..2).any(|k| a.low[k] >= a.high[k])
                || regions[..i]
                    .iter()
                    .any(|b| (0..2).all(|k| a.low[k] < b.high[k] && b.low[k] < a.high[k]))
            {
                return Err(invalid("empty or overlapping room regions"));
            }
        }
        Ok(Self { regions, margin })
    }
    pub fn destination(&self, point: [i64; 2], current: SocketAddr) -> Option<SocketAddr> {
        let owner = self
            .regions
            .iter()
            .find(|r| (0..2).all(|i| point[i] >= r.low[i] && point[i] < r.high[i]))?;
        if owner.address == current
            || self.regions.iter().any(|r| {
                r.address == current
                    && (0..2).all(|i| {
                        point[i] >= r.low[i].saturating_sub(self.margin)
                            && (point[i] < r.high[i]
                                || point[i].abs_diff(r.high[i]) < self.margin as u64)
                    })
            })
        {
            return None;
        }
        Some(owner.address)
    }
}

pub struct FailoverClient<S> {
    endpoints: Vec<SocketAddr>,
    identity: Identity,
    name: Option<String>,
    active: Option<RoomClient<S>>,
    index: usize,
    account: NetId,
    last: Instant,
    timeout: Duration,
}
impl<S: DeserializeOwned> FailoverClient<S> {
    pub async fn connect_tls(
        endpoints: &[SocketAddr],
        identity: Identity,
        server_name: Option<&str>,
        timeout: Duration,
    ) -> io::Result<Self> {
        let unique = endpoints.iter().collect::<std::collections::BTreeSet<_>>();
        if endpoints.is_empty()
            || endpoints.len() > 16
            || unique.len() != endpoints.len()
            || timeout.is_zero()
        {
            return Err(invalid(
                "expected 1 to 16 distinct rooms and a nonzero timeout",
            ));
        }
        let mut error = None;
        for (index, &addr) in endpoints.iter().enumerate() {
            match Self::baseline(addr, &identity, server_name, timeout).await {
                Ok((account, client)) => {
                    return Ok(Self {
                        endpoints: endpoints.to_vec(),
                        identity,
                        name: server_name.map(str::to_owned),
                        active: Some(client),
                        index,
                        account,
                        last: Instant::now(),
                        timeout,
                    });
                }
                Err(e) => error = Some(e),
            }
        }
        Err(error.unwrap_or_else(|| invalid("no room available")))
    }
    async fn baseline(
        addr: SocketAddr,
        identity: &Identity,
        name: Option<&str>,
        timeout: Duration,
    ) -> io::Result<(NetId, RoomClient<S>)> {
        tokio::time::timeout(timeout, async {
            let mut client = RoomClient::connect_tls(addr, identity.duplicate(), name).await?;
            loop {
                if client.poll()? > 0
                    && let Some(id) = client.id()
                {
                    return Ok((id, client));
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await?
    }
    pub fn id(&self) -> NetId {
        self.account
    }
    pub(super) fn room(&self) -> Option<&RoomClient<S>> {
        self.active.as_ref()
    }
    pub fn address(&self) -> Option<SocketAddr> {
        self.active.as_ref().map(|_| self.endpoints[self.index])
    }
    pub fn state(&self) -> Option<&StateFrame<S>> {
        self.active.as_ref()?.state()
    }
    pub fn rejection(&mut self) -> Option<(u64, String)> {
        self.active.as_mut()?.rejection()
    }
    pub fn submit(&mut self, tick: u64, input: &impl Serialize) -> io::Result<()> {
        self.active
            .as_mut()
            .ok_or(io::ErrorKind::NotConnected)?
            .submit(tick, input)
    }
    /// Route using only the last confirmed value for this account. The host
    /// can call this after polling. A failed switch leaves poll() available
    /// for normal failover and never resends inputs from the previous stream.
    pub async fn route(
        &mut self,
        routes: &RoomRoutes,
        position: impl FnOnce(&S) -> [i64; 2],
    ) -> io::Result<Option<RoomUpdate>> {
        let current = self.address().ok_or(io::ErrorKind::NotConnected)?;
        let Some(value) = self.state().and_then(|s| s.get(self.account)) else {
            return Ok(None);
        };
        let Some(destination) = routes.destination(position(value), current) else {
            return Ok(None);
        };
        self.migrate(destination).await.map(Some)
    }

    /// Switch deliberately between configured TLS rooms backed by the same
    /// checkpoint service. Release the old socket before claiming the player.
    pub async fn migrate(&mut self, destination: SocketAddr) -> io::Result<RoomUpdate> {
        let Some(index) = self.endpoints.iter().position(|&addr| addr == destination) else {
            return Err(invalid("destination is not a configured room"));
        };
        let previous = self.address().ok_or(io::ErrorKind::NotConnected)?;
        if previous == destination {
            return Ok(RoomUpdate::Frames(0));
        }
        self.active = None;
        let timeout = self.timeout;
        let client = tokio::time::timeout(timeout, async {
            // The old room may observe EOF one or more ticks after the new
            // room's first lease request. Never have two local owners.
            let mut delay = Duration::from_millis(8);
            loop {
                match Self::baseline(destination, &self.identity, self.name.as_deref(), timeout)
                    .await
                {
                    Ok((account, client)) if account == self.account => return Ok(client),
                    Ok(_) => return Err(invalid("handoff changed account identity")),
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::UnexpectedEof
                                | io::ErrorKind::ConnectionReset
                                | io::ErrorKind::BrokenPipe
                        ) =>
                    {
                        tokio::time::sleep(delay).await;
                        delay = (delay * 2).min(Duration::from_millis(160));
                    }
                    Err(e) => return Err(e),
                }
            }
        })
        .await??;
        self.active = Some(client);
        self.index = index;
        self.last = Instant::now();
        Ok(RoomUpdate::Reconnected {
            previous,
            current: destination,
        })
    }

    /// Poll regularly on the owning async task. If a complete rotation fails,
    /// state stays unavailable and the next poll can retry.
    pub async fn poll(&mut self) -> io::Result<RoomUpdate> {
        if let Some(active) = &mut self.active {
            match active.poll() {
                Ok(0) if self.last.elapsed() >= self.timeout => {}
                Ok(count) => {
                    if count > 0 {
                        self.last = Instant::now();
                    }
                    return Ok(RoomUpdate::Frames(count));
                }
                Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                    self.active = None;
                    return Err(e);
                }
                Err(_) => {}
            }
        }
        self.active = None;
        let previous = self.endpoints[self.index];
        let mut errors = vec![];
        for offset in 1..=self.endpoints.len() {
            let index = (self.index + offset) % self.endpoints.len();
            let current = self.endpoints[index];
            match Self::baseline(current, &self.identity, self.name.as_deref(), self.timeout).await
            {
                Ok((account, client)) if account == self.account => {
                    self.active = Some(client);
                    self.index = index;
                    self.last = Instant::now();
                    return Ok(RoomUpdate::Reconnected { previous, current });
                }
                Ok(_) => errors.push(format!("{current} account mismatch")),
                Err(e) => errors.push(format!("{current} {e}")),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotConnected,
            errors.join(", "),
        ))
    }
}
