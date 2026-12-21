//! Exercise the room protocol on loopback or against a dedicated motion server.
use clap::Parser;
use std::{
    fs::File,
    io::{self, Write},
    path::PathBuf,
    time::{Duration, Instant},
};
use xrack_game::network::room::{MotionRoom, Position, RoomClient, motion_room, step_motion};
#[derive(Parser)]
struct Options {
    #[command(flatten)]
    external: External,
    #[arg(long, default_value_t=64, value_parser=clap::value_parser!(u16).range(1..=256))]
    clients: u16,
    #[arg(long, default_value_t=120, value_parser=clap::value_parser!(u32).range(1..=100000))]
    ticks: u32,
    /// Delay each direction of each TCP link by this many milliseconds.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u32).range(0..=500))]
    latency_ms: u32,
    /// Add a bounded, repeatable variation to each forwarded block.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u32).range(0..=500))]
    jitter_ms: u32,
    #[arg(long)]
    csv: Option<PathBuf>,
}
#[cfg(not(test))]
fn main() -> io::Result<()> {
    benchmark(Options::parse())
}

#[test]
fn many_tcp_clients_finish_even_when_the_cooperative_budget_is_exhausted() -> io::Result<()> {
    benchmark(Options {
        external: Default::default(),
        clients: 96,
        ticks: 12,
        csv: None,
        latency_ms: 0,
        jitter_ms: 0,
    })
}

#[test]
fn delayed_streams_keep_the_confirmed_state() -> io::Result<()> {
    benchmark(Options {
        external: Default::default(),
        clients: 4,
        ticks: 12,
        csv: None,
        latency_ms: 2,
        jitter_ms: 3,
    })
}

// Delay complete stream blocks rather than dropping bytes from a TCP
// stream, which would corrupt the protocol. Each direction has its own task.
async fn forward(
    mut reader: tokio::net::tcp::OwnedReadHalf,
    mut writer: tokio::net::tcp::OwnedWriteHalf,
    mut seed: u64,
    lag: u32,
    jitter: u32,
) -> io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buf = vec![0; 65536];
    loop {
        let len = reader.read(&mut buf).await?;
        if len == 0 {
            return writer.shutdown().await;
        }
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let wait = u64::from(lag) + (seed >> 32) % (u64::from(jitter) + 1);
        if wait > 0 {
            tokio::time::sleep(Duration::from_millis(wait)).await;
        }
        writer.write_all(&buf[..len]).await?;
    }
}

async fn relay_room(
    listener: tokio::net::TcpListener,
    target: std::net::SocketAddr,
    lag: u32,
    jitter: u32,
    mut seed: u64,
) -> io::Result<()> {
    let mut streams = tokio::task::JoinSet::new();
    loop {
        let (socket, _) = listener.accept().await?;
        while let Some(done) = streams.try_join_next() {
            if let Err(e) = done.map_err(io::Error::other)?
                && !matches!(
                    io::Error::kind(&e),
                    io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
                )
            {
                return Err(e);
            }
        }
        if streams.len() >= 512 {
            return Err(io::Error::other("Too many active room relays"));
        }
        seed = seed.wrapping_add(2);
        streams.spawn(async move {
            let upstream = tokio::time::timeout(
                Duration::from_secs(4),
                tokio::net::TcpStream::connect(target),
            )
            .await??;
            upstream.set_nodelay(true)?;
            socket.set_nodelay(true)?;
            let (a, b) = socket.into_split();
            let (c, d) = upstream.into_split();
            let mut pair = tokio::task::JoinSet::new();
            pair.spawn(forward(a, d, seed * 2, lag, jitter));
            pair.spawn(forward(c, b, seed * 2 + 1, lag, jitter));
            pair.join_next()
                .await
                .ok_or_else(|| io::Error::other("Missing relay stream"))?
                .map_err(io::Error::other)?
        });
    }
}

fn benchmark(options: Options) -> io::Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(run(options))
}
async fn drain(room: &mut MotionRoom, clients: &mut [RoomClient<Position>]) -> io::Result<()> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        room.flush_outbound();
        let mut pending = false;
        for c in clients.iter_mut() {
            c.poll()?;
            if let Some((tick, error)) = c.rejection() {
                return Err(io::Error::other(format!(
                    "input rejected on tick {tick} {error}"
                )));
            }
            pending |= c.state().is_none_or(|s| s.tick() != room.tick());
        }
        if !pending {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(io::Error::other(format!(
                "replication timeout {:?}",
                room.replication_stats()
            )));
        }
        tokio::task::yield_now().await;
    }
}
async fn run(opt: Options) -> io::Result<()> {
    let n = usize::from(opt.clients);
    if let Some(addr) = opt.external.connect {
        if let Some(other) = opt.external.handoff_to {
            if opt.ticks < 2 || !opt.ticks.is_multiple_of(2) || addr == other {
                return Err(io::Error::other(
                    "Handoff requires two distinct rooms and an even number of steps",
                ));
            }
            let mut endpoints = [addr, other];
            let mut relays = tokio::task::JoinSet::new();
            if opt.latency_ms != 0 || opt.jitter_ms != 0 {
                // The relay never terminates TLS. Without a DNS override the
                // verifier must continue to check the original IP, not the proxy.
                if opt.external.server_name.is_none() && addr.ip() != other.ip() {
                    return Err(io::Error::other(
                        "Provide the shared TLS server name for delayed rooms with different IPs",
                    ));
                }
                for (i, endpoint) in endpoints.iter_mut().enumerate() {
                    let target = *endpoint;
                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
                    *endpoint = listener.local_addr()?;
                    relays.spawn(relay_room(
                        listener,
                        target,
                        opt.latency_ms,
                        opt.jitter_ms,
                        i as u64,
                    ));
                }
            }
            let result = handoff(&opt, endpoints).await;
            if let Some(done) = relays.try_join_next() {
                done.map_err(io::Error::other)??;
            }
            return result;
        }
        if opt.latency_ms != 0 || opt.jitter_ms != 0 || n < 2 || opt.ticks < 2 {
            return Err(io::Error::other(
                "Use at least two clients and two ticks without the local delay proxy",
            ));
        }
        return external_run(&opt, addr).await;
    }
    let mut file = opt.csv.map(File::create_new).transpose()?;
    if let Some(out) = &mut file {
        writeln!(
            out,
            "tick,clients,server_us,round_us,captures,encodes,payload_bytes,queued_bytes"
        )?;
    }
    let mut room = motion_room(([127, 0, 0, 1], 0).into(), n, Duration::from_millis(20)).await?;
    let mut clients = Vec::with_capacity(n);
    let mut links = tokio::task::JoinSet::new();
    let proxy = if opt.latency_ms + opt.jitter_ms > 0 {
        Some(tokio::net::TcpListener::bind("127.0.0.1:0").await?)
    } else {
        None
    };
    // Admit no more than the listener's per-tick accept budget.
    while clients.len() < n {
        for _ in 0..(n - clients.len()).min(16) {
            if let Some(proxy) = &proxy {
                let client = RoomClient::<Position>::connect(proxy.local_addr()?).await?;
                let (down, _) = proxy.accept().await?;
                let up = tokio::net::TcpStream::connect(room.address()?).await?;
                down.set_nodelay(true)?;
                up.set_nodelay(true)?;
                let (a, b) = down.into_split();
                let (c, d) = up.into_split();
                let seed = clients.len() as u64 * 2;
                links.spawn(forward(a, d, seed, opt.latency_ms, opt.jitter_ms));
                links.spawn(forward(c, b, seed + 1, opt.latency_ms, opt.jitter_ms));
                clients.push(client);
            } else {
                clients.push(RoomClient::<Position>::connect(room.address()?).await?);
            }
        }
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            step_motion(&mut room)?;
            if room.peers() == clients.len() {
                break;
            }
            if Instant::now() >= until {
                return Err(io::ErrorKind::TimedOut.into());
            }
            tokio::task::yield_now().await;
        }
        drain(&mut room, &mut clients).await?;
    }
    let mut server = Vec::new();
    let mut rounds = Vec::new();
    let mut total = 0u64;
    for tick in 0..opt.ticks + 4 {
        let start = Instant::now();
        // Four ticks of lead, followed by three drain ticks. All clients
        // move, so the shared delta actually contains every entity.
        for c in &mut clients {
            c.submit(room.tick() + 4, &[1i16, 0])?;
        }
        let now = Instant::now();
        step_motion(&mut room)?;
        let micros = now.elapsed().as_micros();
        drain(&mut room, &mut clients).await?;
        let elapsed = start.elapsed().as_micros();
        let stats = room.replication_stats();
        if stats.captures != 1 || stats.encodes != 1 || stats.deltas != n || stats.full != 0 {
            return Err(io::Error::other(format!(
                "unexpected replication {stats:?}"
            )));
        }
        if tick >= 4 {
            server.push(micros);
            rounds.push(elapsed);
            total += stats.payload_bytes;
            if let Some(out) = &mut file {
                writeln!(
                    out,
                    "{},{n},{micros},{elapsed},{},{},{},{}",
                    room.tick(),
                    stats.captures,
                    stats.encodes,
                    stats.payload_bytes,
                    stats.queued_bytes
                )?;
            }
        }
    }
    for _ in 0..3 {
        step_motion(&mut room)?;
        drain(&mut room, &mut clients).await?;
    }
    if let Some(result) = links.try_join_next() {
        result??;
        return Err(io::Error::other("link ended before the final tick"));
    }
    let expected = Position([i64::from(opt.ticks) + 4, 0]);
    let ids: std::collections::BTreeSet<_> = clients.iter().filter_map(RoomClient::id).collect();
    if ids.len() != n
        || clients.iter().any(|c| {
            c.state().is_none_or(|s| {
                s.iter().len() != n
                    || s.iter()
                        .any(|(id, _, p)| !ids.contains(&id) || *p != expected)
            })
        })
    {
        return Err(io::Error::other("client states diverged"));
    }
    println!(
        "clients={n} ticks={} captures_per_tick=1 encodes_per_tick=1 payload_bytes={total} verified_pairs={}",
        opt.ticks,
        n * n
    );
    for (label, values) in [
        ("server_us", server.as_mut_slice()),
        ("round_us", rounds.as_mut_slice()),
    ] {
        values.sort_unstable();
        println!(
            "{label} p50={} p95={} max={}",
            values[values.len().div_ceil(2) - 1],
            values[(95 * values.len()).div_ceil(100) - 1],
            values[values.len() - 1]
        );
    }
    Ok(())
}

#[derive(clap::Args, Default)]
struct External {
    /// Address of a dedicated motion room with global replication.
    #[arg(long)]
    connect: Option<std::net::SocketAddr>,
    /// Migrate dedicated test accounts to this authenticated room and back.
    #[arg(long, requires_all=["connect","identities"])]
    handoff_to: Option<std::net::SocketAddr>,
    /// Repeat the complete outward and return trip for every client.
    #[arg(long,requires="handoff_to",value_parser=clap::value_parser!(u16).range(1..=1000))]
    round_trips: Option<u16>,
    /// Directory with a distinct TLS identity in each numbered subdirectory.
    #[arg(long, requires = "connect")]
    identities: Option<PathBuf>,
    #[arg(long, requires = "identities")]
    server_name: Option<String>,
}

type Peer = RoomClient<Position>;

async fn external_run(opt: &Options, addr: std::net::SocketAddr) -> io::Result<()> {
    use std::collections::BTreeMap;
    use xrack_game::{replication::NetId, transport::Identity};
    if !addr.ip().is_loopback() && opt.external.identities.is_none() {
        return Err(io::Error::other(
            "Remote motion rooms require client identities",
        ));
    }
    let connect = |slot: usize| async move {
        if let Some(root) = &opt.external.identities {
            Peer::connect_tls(
                addr,
                Identity::load(&root.join(slot.to_string()))?,
                opt.external.server_name.as_deref(),
            )
            .await
        } else {
            Peer::connect(addr).await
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
async fn handoff(opt: &Options, endpoints: [std::net::SocketAddr; 2]) -> io::Result<()> {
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
