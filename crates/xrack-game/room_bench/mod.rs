//! Exercise the room protocol on loopback or against a dedicated motion server.
mod external;
mod paced;
mod relay;
use clap::Parser;
use external::{external_run, handoff};
use relay::{forward, relay_room};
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
    /// Advance a loopback authority at a fixed wall-clock cadence without
    /// waiting for all clients after each tick. Record the slowest replica.
    #[arg(long,conflicts_with="connect",value_parser=clap::value_parser!(u16).range(1..=240))]
    paced_hz: Option<u16>,
    /// Number of ticks from sampling input to the desired authoritative tick.
    #[arg(long,requires="paced_hz",value_parser=clap::value_parser!(u16).range(1..=120))]
    lead_ticks: Option<u16>,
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
        paced_hz: None,
        lead_ticks: None,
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
        paced_hz: None,
        lead_ticks: None,
        latency_ms: 2,
        jitter_ms: 3,
    })
}

fn benchmark(options: Options) -> io::Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(if options.paced_hz.is_some() {
            std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 6))
        } else {
            2
        })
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
        if n < 2 || opt.ticks < 2 {
            return Err(io::Error::other("Use at least two clients and two ticks"));
        }
        return external_run(&opt, addr).await;
    }
    let mut file = opt.csv.as_ref().map(File::create_new).transpose()?;
    if opt.paced_hz.is_none()
        && let Some(out) = &mut file
    {
        writeln!(
            out,
            "tick,clients,server_us,round_us,captures,encodes,payload_bytes,queued_bytes"
        )?;
    }
    let period = Duration::from_secs_f64(1. / f64::from(opt.paced_hz.unwrap_or(50)));
    let mut room = motion_room(([127, 0, 0, 1], 0).into(), n, period).await?;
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
    if let Some(hz) = opt.paced_hz {
        // Keep the client endpoints alive until the relay health check.
        paced::stream_ticks(&opt, hz, period, &mut room, &mut clients, file).await?;
        if let Some(done) = links.try_join_next() {
            done??;
            return Err(io::Error::other("A relay closed before convergence"));
        }
        return Ok(());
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
