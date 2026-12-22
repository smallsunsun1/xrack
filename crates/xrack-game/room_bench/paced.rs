use super::{Options, Peer};
use std::{
    fs::File,
    io::{self, Write},
    time::{Duration, Instant},
};
use xrack_game::network::room::{MotionRoom, Position, step_motion};
// Process replicas as independent Tokio clients. The authoritative thread
// only reads progress counters and never spends its tick decoding clients.
struct Replicas {
    workers: tokio::task::JoinSet<io::Result<Vec<Peer>>>,
    batches: Vec<(
        tokio::sync::mpsc::Sender<u64>,
        std::sync::Arc<std::sync::atomic::AtomicU64>,
    )>,
}
impl Replicas {
    fn start(peers: Vec<Peer>, initial: u64) -> Self {
        use std::sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        };
        let mut workers = tokio::task::JoinSet::new();
        let mut batches = Vec::new();
        let mut iter = peers.into_iter();
        let mut first = 0;
        while iter.len() > 0 {
            let mut group = iter.by_ref().take(32).collect::<Vec<_>>();
            let start = first;
            first += group.len();
            let (tx, mut input) = tokio::sync::mpsc::channel::<u64>(32);
            let progress = Arc::new(AtomicU64::new(initial));
            batches.push((tx, progress.clone()));
            workers.spawn(async move {
                loop {
                    match tokio::time::timeout(Duration::from_millis(1), input.recv()).await {
                        Ok(None) => return Ok(group),
                        Ok(Some(tick)) => {
                            for (i, c) in group.iter_mut().enumerate() {
                                let slot = start + i;
                                c.submit(
                                    tick,
                                    &[
                                        if slot % 2 == 0 { 1i16 } else { -1 },
                                        i16::from(slot % 3 == 0),
                                    ],
                                )?;
                            }
                        }
                        Err(_) => {}
                    }
                    let mut slowest = u64::MAX;
                    for c in &mut group {
                        c.poll()?;
                        if let Some((tick, reason)) = c.rejection() {
                            return Err(io::Error::other(format!(
                                "Client {:?} input rejected at {tick}: {reason}",
                                c.id()
                            )));
                        }
                        slowest = slowest.min(
                            c.state()
                                .ok_or_else(|| io::Error::other("Client lost its baseline"))?
                                .tick(),
                        );
                    }
                    progress.store(slowest, Ordering::Release);
                }
            });
        }
        Self { workers, batches }
    }
    fn submit(&self, tick: u64) -> io::Result<()> {
        for (tx, _) in &self.batches {
            tx.try_send(tick)
                .map_err(|e| io::Error::other(format!("Client input queue at {tick}: {e}")))?;
        }
        Ok(())
    }
    fn confirmed(&mut self, now: u64) -> io::Result<u64> {
        if let Some(result) = self.workers.try_join_next() {
            result.map_err(io::Error::other)??;
            return Err(io::Error::other("A client group ended before convergence"));
        }
        Ok(self.batches.iter().fold(now, |n, (_, latest)| {
            n.min(latest.load(std::sync::atomic::Ordering::Acquire))
        }))
    }
    async fn finish(mut self) -> io::Result<Vec<Peer>> {
        self.batches.clear();
        let mut peers = vec![];
        while let Some(result) = self.workers.join_next().await {
            peers.extend(result.map_err(io::Error::other)??);
        }
        Ok(peers)
    }
}

#[derive(Clone)]
struct Sample {
    sent: Instant,
    tick: u64,
    start_late: u128,
    work: u128,
    slowest_lag: u64,
    confirmed: Option<u128>,
    payload: u64,
    queued: usize,
}

/// Observe acknowledgements while the authority keeps its own clock.
/// The confirmation time is when this client harness first saw *all*
/// clients at or beyond the tick, not a transport-level RTT measurement.
fn observe(
    room: &mut MotionRoom,
    clients: &mut Replicas,
    samples: &mut [Sample],
    done: &mut usize,
) -> io::Result<u64> {
    room.flush_outbound();
    let slowest = clients.confirmed(room.tick())?;
    let observed = Instant::now();
    while let Some(row) = samples.get_mut(*done).filter(|r| r.tick <= slowest) {
        row.confirmed = Some(observed.duration_since(row.sent).as_micros());
        *done += 1;
    }
    Ok(room.tick() - slowest)
}
pub(super) async fn stream_ticks(
    opt: &Options,
    hz: u16,
    period: Duration,
    room: &mut MotionRoom,
    clients: &mut Vec<Peer>,
    mut file: Option<File>,
) -> io::Result<()> {
    let lead = opt
        .lead_ticks
        .map(u32::from)
        .unwrap_or_else(|| ((opt.latency_ms + opt.jitter_ms) * u32::from(hz)).div_ceil(1000) + 5);
    if lead > 120 {
        return Err(io::Error::other(
            "Link delay exceeds the motion room input window",
        ));
    }
    let mut samples = Vec::with_capacity((opt.ticks + lead) as usize);
    let n = clients.len();
    let mut expected = std::collections::BTreeMap::new();
    for (i, c) in clients.iter().enumerate() {
        let id = c
            .id()
            .ok_or_else(|| io::Error::other("Client not admitted"))?;
        // Different movement patterns also detect misrouted commands.
        let direction = if i % 2 == 0 { 1 } else { -1 };
        let reverse = if i % 3 == 0 { 1 } else { 0 };
        expected.insert(
            id,
            Position([
                direction * i64::from(opt.ticks),
                reverse * i64::from(opt.ticks),
            ]),
        );
    }
    let mut replicas = Replicas::start(std::mem::take(clients), room.tick());
    let epoch = Instant::now();
    let mut done = 0;
    let mut missed = 0;
    let mut elapsed = Duration::ZERO;
    for index in 0..opt.ticks + lead - 1 {
        let due = epoch + period * index;
        while Instant::now() < due {
            observe(room, &mut replicas, &mut samples, &mut done)?;
            let delay = due
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(2));
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
        }
        let now = Instant::now();
        let late = now.saturating_duration_since(due);
        if index < opt.ticks {
            replicas.submit(room.tick() + u64::from(lead))?;
        }
        let start = Instant::now();
        step_motion(room)?;
        let work = start.elapsed().as_micros();
        let stats = room.replication_stats();
        if room.peers() != n
            || stats.captures != 1
            || stats.encodes != 1
            || stats.deltas != n
            || stats.full != 0
        {
            return Err(io::Error::other(format!(
                "Unexpected replication during stream: {stats:?}"
            )));
        }
        samples.push(Sample {
            sent: start,
            tick: room.tick(),
            start_late: late.as_micros(),
            work,
            slowest_lag: 0,
            confirmed: None,
            payload: stats.payload_bytes,
            queued: stats.queued_bytes,
        });
        let lag = observe(room, &mut replicas, &mut samples, &mut done)?;
        samples[index as usize].slowest_lag = lag;
        elapsed = epoch.elapsed();
        if elapsed > period * (index + 1) {
            missed += 1;
        }
    }
    let timeout = Instant::now() + Duration::from_secs(5);
    while done < samples.len() {
        observe(room, &mut replicas, &mut samples, &mut done)?;
        if done < samples.len() {
            if Instant::now() >= timeout {
                return Err(io::Error::other(
                    "Timed out waiting for the slowest replica",
                ));
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    *clients = replicas.finish().await?;
    if clients.len() != n
        || expected.len() != n
        || clients.iter().any(|c| {
            c.state().is_none_or(|frame| {
                frame.tick() != room.tick()
                    || frame.iter().len() != n
                    || frame.iter().any(|(id, _, p)| expected.get(&id) != Some(p))
            })
        })
    {
        return Err(io::Error::other(
            "Paced room did not converge to the submitted motions",
        ));
    }
    if let Some(out) = file.as_mut() {
        writeln!(
            out,
            "tick,clients,start_late_us,server_us,slowest_lag_ticks,all_confirmed_us,payload_bytes,queued_bytes"
        )?;
        for s in &samples {
            writeln!(
                out,
                "{},{n},{},{},{},{},{},{}",
                s.tick,
                s.start_late,
                s.work,
                s.slowest_lag,
                s.confirmed
                    .ok_or_else(|| io::Error::other("Missing confirmation"))?,
                s.payload,
                s.queued
            )?;
        }
        out.flush()?;
    }
    let mut confirmed = samples
        .iter()
        .filter_map(|r| r.confirmed)
        .collect::<Vec<_>>();
    confirmed.sort_unstable();
    let mut costs = samples.iter().map(|s| s.work).collect::<Vec<_>>();
    costs.sort_unstable();
    let p95 = (costs.len() * 95).div_ceil(100) - 1;
    println!(
        "paced_hz={hz} lead_ticks={lead} inputs={} ticks={} clients={n} verified_pairs={} elapsed_ms={} missed={missed} server_p95_us={} all_confirmed_p95_us={} slowest_lag_ticks={}",
        opt.ticks,
        samples.len(),
        n * n,
        elapsed.as_millis(),
        costs[p95],
        confirmed[p95],
        samples
            .iter()
            .map(|s| s.slowest_lag)
            .max()
            .unwrap_or_default()
    );
    Ok(())
}

#[test]
fn paced_server_accepts_pipelined_delayed_commands_and_verifies_every_replica() -> io::Result<()> {
    super::benchmark(Options {
        external: Default::default(),
        clients: 8,
        ticks: 18,
        latency_ms: 24,
        jitter_ms: 7,
        csv: None,
        paced_hz: Some(60),
        lead_ticks: Some(9),
    })
}
