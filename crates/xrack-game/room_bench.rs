//! Exercise the complete framed room protocol on TCP loopback. No external endpoint.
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
