use super::{Options, Peer};
use std::{
    fs::File,
    io::{self, Write},
    time::{Duration, Instant},
};
use xrack_game::network::room::Position;
pub(super) async fn external_run(opt: &Options, addr: std::net::SocketAddr) -> io::Result<()> {
    use std::collections::BTreeMap;
    use xrack_game::{replication::NetId, transport::Identity};
    if !addr.ip().is_loopback() && opt.external.identities.is_none() {
        return Err(io::Error::other(
            "Remote motion rooms require client identities",
        ));
    }
    let mut links = tokio::task::JoinSet::new();
    let endpoint = if opt.latency_ms != 0 || opt.jitter_ms != 0 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let proxy = listener.local_addr()?;
        links.spawn(super::relay::relay_room(
            listener,
            addr,
            opt.latency_ms,
            opt.jitter_ms,
            0,
        ));
        proxy
    } else {
        addr
    };
    let connect = |slot: usize| async move {
        if let Some(root) = &opt.external.identities {
            let ip = addr.ip().to_string();
            Peer::connect_tls(
                endpoint,
                Identity::load(&root.join(slot.to_string()))?,
                opt.external.server_name.as_deref().or(Some(ip.as_str())),
            )
            .await
        } else {
            Peer::connect(endpoint).await
        }
    };
    let n = usize::from(opt.clients);
    let mut csv = opt.csv.as_ref().map(File::create_new).transpose()?;
    if let Some(out) = &mut csv {
        writeln!(
            out,
            "tick,clients,submitted_ticks,confirmation_us,verified_pairs"
        )?;
    }
    let mut clients: Vec<Peer> = Vec::with_capacity(n);
    let mut expected = BTreeMap::<NetId, Position>::new();
    let mut remaining = opt.ticks;
    let mut confirmations = vec![];
    let mut verified = 0;
    let half = opt.ticks / 2;
    // Let a second group join an already moving world. Anonymous clients
    // also exercise removal and replacement of a disconnected participant.
    let mut replaced = 0;
    while remaining > 0 {
        let count = if remaining > half { n.div_ceil(2) } else { n };
        if clients.len() < count {
            if !clients.is_empty() && clients.len() > 1 && opt.external.identities.is_none() {
                let lost = clients
                    .pop()
                    .and_then(|p| p.id())
                    .ok_or_else(|| io::Error::other("Missing departing peer"))?;
                expected.remove(&lost);
                wait_for(&mut clients, 0).await?;
                replaced += 1;
            }
            let first = clients.len();
            for slot in first..count {
                let peer = tokio::time::timeout(Duration::from_secs(10), connect(slot))
                    .await
                    .map_err(|_| io::Error::other("Connection timeout"))??;
                clients.push(peer);
            }
            wait_for(&mut clients, 0).await?;
            for client in &clients[first..] {
                let id = client
                    .id()
                    .ok_or_else(|| io::Error::other("Missing room identity"))?;
                let initial = client
                    .state()
                    .and_then(|s| s.get(id))
                    .copied()
                    .ok_or_else(|| io::Error::other("Missing baseline"))?;
                if expected.insert(id, initial).is_some() {
                    return Err(io::Error::other("Duplicate client identity"));
                }
            }
        }
        let lead = clients
            .iter()
            .filter_map(|p| p.state().map(|s| s.tick()))
            .max()
            .unwrap_or_default()
            .checked_add(8)
            .ok_or_else(|| io::Error::other("Room clock overflow"))?;
        let steps = if remaining > half {
            remaining - half
        } else {
            remaining
        }
        .min(8);
        let until = lead
            .checked_add(u64::from(steps) - 1)
            .ok_or_else(|| io::Error::other("Room clock overflow"))?;
        let started = Instant::now();
        for (i, client) in clients.iter_mut().enumerate() {
            let direction = [
                if i % 2 == 0 { 1i16 } else { -1 },
                if i % 3 == 0 { -1 } else { 0 },
            ];
            let state = client
                .id()
                .and_then(|id| expected.get_mut(&id))
                .ok_or_else(|| io::Error::other("Unregistered client"))?;
            for tick in lead..=until {
                client.submit(tick, &direction)?;
                for (axis, step) in state.0.iter_mut().zip(direction) {
                    *axis = axis.saturating_add(i64::from(step));
                }
            }
        }
        wait_for(&mut clients, until).await?;
        let elapsed = started.elapsed().as_micros();
        for client in &clients {
            let state = client
                .state()
                .ok_or_else(|| io::Error::other("Lost room state"))?;
            if expected.iter().any(|(&id, p)| state.get(id) != Some(p)) {
                return Err(io::Error::other(format!(
                    "Motion state diverged at tick {until}"
                )));
            }
        }
        verified += count * count;
        confirmations.push(elapsed);
        if let Some(out) = &mut csv {
            writeln!(out, "{until},{count},{steps},{elapsed},{}", count * count)?;
        }
        remaining -= steps;
    }
    if let Some(result) = links.try_join_next() {
        result.map_err(io::Error::other)??;
    }
    confirmations.sort_unstable();
    println!(
        "external_clients={n} ticks={} late_joined={} replaced={replaced} verified_pairs={verified} confirmation_p95_us={}",
        opt.ticks,
        n / 2,
        confirmations[(95 * confirmations.len()).div_ceil(100) - 1]
    );
    Ok(())
}

async fn wait_for(clients: &mut [Peer], tick: u64) -> io::Result<()> {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let mut arrived = true;
        let n = clients.len();
        for peer in clients.iter_mut() {
            peer.poll()?;
            if let Some((at, reason)) = peer.rejection() {
                return Err(io::Error::other(format!(
                    "Command rejected at tick {at}: {reason}"
                )));
            }
            arrived &= peer
                .state()
                .is_some_and(|s| s.tick() >= tick && s.iter().len() == n);
        }
        if arrived {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(io::Error::other(format!(
                "Timed out waiting for {n} peers at tick {tick}"
            )));
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

struct Leg {
    previous: u64,
    current: u64,
    elapsed: u128,
    at: Position,
}
pub(super) async fn handoff(opt: &Options, endpoints: [std::net::SocketAddr; 2]) -> io::Result<()> {
    let root = opt
        .external
        .identities
        .as_ref()
        .ok_or_else(|| io::Error::other("Missing client identities"))?;
    let trips = opt.external.round_trips.unwrap_or(1);
    let mut out = opt.csv.as_ref().map(File::create_new).transpose()?;
    let mut tasks = tokio::task::JoinSet::new();
    let half = opt.ticks / 2;
    for slot in 0..opt.clients {
        let identity = xrack_game::transport::Identity::load(&root.join(slot.to_string()))?;
        let name = opt.external.server_name.clone().or_else(|| {
            (opt.latency_ms > 0 || opt.jitter_ms > 0)
                .then(|| opt.external.connect.map(|a| a.ip().to_string()))
                .flatten()
        });
        tasks.spawn(async move {
            let (id, legs) = migrate_player(identity, name.as_deref(), endpoints, half, trips)
                .await
                .map_err(|e| io::Error::other(format!("Client {slot} failed: {e}")))?;
            Ok::<_, io::Error>((slot, id, legs))
        });
    }
    let mut reports = std::collections::BTreeMap::new();
    let mut ids = std::collections::BTreeSet::new();
    while let Some(item) = tasks.join_next().await {
        let (slot, id, legs) = item.map_err(io::Error::other)??;
        if !ids.insert(id) {
            return Err(io::Error::other("Repeated migration account"));
        }
        reports.insert(slot, legs);
    }
    let mut samples = Vec::new();
    if let Some(file) = &mut out {
        writeln!(
            file,
            "client,round,leg,commands,previous_tick,current_tick,handoff_us,x,z"
        )?;
    }
    for (slot, legs) in reports {
        for (i, leg) in legs.into_iter().enumerate() {
            samples.push(leg.elapsed);
            if let Some(file) = &mut out {
                writeln!(
                    file,
                    "{slot},{},{},{half},{},{},{},{},{}",
                    i / 2,
                    i % 2,
                    leg.previous,
                    leg.current,
                    leg.elapsed,
                    leg.at.0[0],
                    leg.at.0[1]
                )?;
            }
        }
    }
    if samples.is_empty() {
        return Err(io::Error::other("Empty migration sample"));
    }
    samples.sort_unstable();
    let p = |q: usize| samples[(samples.len() * q).div_ceil(100) - 1];
    println!(
        "clients={} round_trips={trips} migrations={} confirmed_steps={} returned_to_origin=true handoff_p50_us={} handoff_p95_us={} handoff_max_us={} latency_ms={} jitter_ms={}",
        opt.clients,
        samples.len(),
        samples.len() as u64 * u64::from(half),
        p(50),
        p(95),
        p(100),
        opt.latency_ms,
        opt.jitter_ms
    );
    Ok(())
}

async fn migrate_player(
    identity: xrack_game::transport::Identity,
    server_name: Option<&str>,
    endpoints: [std::net::SocketAddr; 2],
    half: u32,
    trips: u16,
) -> io::Result<(xrack_game::replication::NetId, Vec<Leg>)> {
    use xrack_game::network::room::{FailoverClient, RoomUpdate};
    let mut legs = Vec::with_capacity(usize::from(trips) * 2);
    let mut client = FailoverClient::<Position>::connect_tls(
        &endpoints,
        identity,
        server_name,
        Duration::from_secs(4),
    )
    .await?;
    let id = client.id();
    let position = |client: &FailoverClient<Position>| {
        client
            .state()
            .and_then(|s| s.get(id))
            .copied()
            .ok_or_else(|| io::Error::other("Missing player in room snapshot"))
    };
    let tick = |client: &FailoverClient<Position>| {
        client
            .state()
            .map(|s| s.tick())
            .ok_or_else(|| io::Error::other("Missing motion clock"))
    };
    let original = position(&client)?;
    let mut expected = original;
    for _ in 0..trips {
        for leg in 0..2 {
            if client.address() != Some(endpoints[leg]) {
                return Err(io::Error::other("Unexpected source room"));
            }
            let mut remaining = half;
            let direction: i16 = if leg == 0 { 1 } else { -1 };
            while remaining > 0 {
                let count = remaining.min(8);
                let start = tick(&client)?
                    .checked_add(8)
                    .ok_or_else(|| io::Error::other("Motion clock overflow"))?;
                let stop = start
                    .checked_add(u64::from(count) - 1)
                    .ok_or_else(|| io::Error::other("Motion clock overflow"))?;
                for t in start..=stop {
                    expected.0[0] = expected.0[0]
                        .checked_add(i64::from(direction))
                        .ok_or_else(|| io::Error::other("Motion overflow"))?;
                    client.submit(t, &[direction, 0])?;
                }
                tokio::time::timeout(Duration::from_secs(10), async {
                    while tick(&client)? < stop {
                        if matches!(client.poll().await?, RoomUpdate::Reconnected { .. }) {
                            return Err(io::Error::other(
                                "Unexpected disconnect during migration trial",
                            ));
                        }
                        if let Some((_, reason)) = client.rejection() {
                            return Err(io::Error::other(reason));
                        }
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                    Ok::<(), io::Error>(())
                })
                .await??;
                if position(&client)? != expected {
                    return Err(io::Error::other("Unconfirmed movement before handoff"));
                }
                remaining -= count;
            }
            let before = tick(&client)?;
            let started = Instant::now();
            let event = client.migrate(endpoints[1 - leg]).await?;
            let micros = started.elapsed().as_micros();
            if !matches!(event,RoomUpdate::Reconnected{previous,current} if previous==endpoints[leg] && current==endpoints[1-leg])
                || client.id() != id
                || position(&client)? != expected
            {
                return Err(io::Error::other(
                    "Migration baseline changed the player identity or position",
                ));
            }
            legs.push(Leg {
                previous: before,
                current: tick(&client)?,
                elapsed: micros,
                at: expected,
            });
        }
        if position(&client)? != original {
            return Err(io::Error::other("Motion trial did not return to origin"));
        }
    }
    Ok((id, legs))
}
