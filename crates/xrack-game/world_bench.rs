//! Deterministic engine soak. Excludes catalog generation and presentation.
use clap::Parser;
use std::{
    collections::BTreeSet,
    io::{self, Write},
    time::{Duration, Instant},
};
use xrack_assets::{TerrainCell, TerrainStream};
use xrack_ecs::{Component, Reflect, Registry};
use xrack_game::{FixedTime, GameApp, partition::*, replication::StateFrame};

#[derive(Parser)]
struct Options {
    /// Authored cells, with eight actors per cell.
    #[arg(long,default_value_t=12500,value_parser=clap::value_parser!(u32).range(1250..=125000))]
    cells: u32,
    #[arg(long,default_value_t=1200,value_parser=clap::value_parser!(u32).range(60..=1000000))]
    ticks: u32,
    /// Optional failure threshold for a controlled reference machine.
    #[arg(long)]
    p99_us: Option<u64>,
    /// Write one CSV line after each completed tick, including the two streaming sources.
    #[arg(long)]
    trace: Option<std::path::PathBuf>,
}
#[derive(Component, Reflect, Default, Clone)]
struct Counter {
    steps: u64,
}
fn catalog(cells: u32) -> io::Result<WorldPartition> {
    let mut world = WorldPartition::new(format!("grid-v1/{cells}"));
    for n in 0..i64::from(cells) {
        for id in 0..8 {
            let p = WorldPosition::new([n / 25 - 25, n % 25 - 12], [id as f64 * 12., 0., 3.])?;
            world.insert(
                PersistentId::authored(n as u32 + 1, id + 1),
                p,
                Default::default(),
            )?;
        }
    }
    world.seal()?;
    Ok(world)
}
#[derive(Default, Debug)]
struct Metrics {
    peak: usize,
    bytes: usize,
    evictions: u64,
    woke: usize,
    slept: usize,
    packets: usize,
    updates: usize,
    save: usize,
    p99: u64,
}
fn run(opts: &Options) -> Result<Metrics, Box<dyn std::error::Error>> {
    let mut trace = opts
        .trace
        .as_ref()
        .map(std::fs::File::create_new)
        .transpose()?;
    if let Some(out) = &mut trace {
        writeln!(
            out,
            "cells,tick,source_x,source_z,peer_x,peer_z,live,wake,sleep,waiting,deferred,updates,cache_bytes,wire_bytes,step_us"
        )?;
    }
    let mut p = catalog(opts.cells)?;
    let mut registry = Registry::default();
    registry.register::<Counter>("Counter")?;
    let mut app = GameApp::new(Duration::from_millis(20))?;
    app.schedule.add("age", &[], |w, _| {
        let Some(&FixedTime { tick, .. }) = w.resource() else {
            return;
        };
        for (_, c, step) in w.join_mut::<Counter, SimStep>() {
            if step.tick == tick {
                c.steps += step.elapsed;
            }
        }
    });
    let mut stream = TerrainStream::<Vec<u8>>::new(128 * 4096);
    let mut peer = InterestSet::new(1);
    let mut base: Option<StateFrame<u64>> = None;
    let mut metrics = Metrics::default();
    let mut times = Vec::with_capacity(opts.ticks as usize);
    for tick in 1..=u64::from(opts.ticks) {
        let start = Instant::now();
        let x = ((tick / 4) % 64) as i64;
        let cell = [(x - 32).abs() - 16, 0];
        let sources = [
            StreamingSource::near(cell),
            StreamingSource::near([cell[0] + 2, 2]),
        ];
        p.collect(&mut app.world)?;
        let plan = p.plan(&sources)?;
        let wanted = plan
            .cells()
            .iter()
            .map(|&[x, z]| TerrainCell { x, z, lod: 0 })
            .collect::<Vec<_>>();
        stream.update(&wanted, 12, |_| Ok((vec![0; 4096], 4096)))?;
        let loaded = stream
            .cells()
            .map(|(k, _)| [k.x, k.z])
            .collect::<BTreeSet<_>>();
        let report = p.advance(
            &mut app.world,
            &registry,
            tick,
            &plan,
            SimulationBudget::default(),
            |cell| loaded.contains(&cell),
        )?;
        for &e in &report.woke {
            if !app.world.has::<Counter>(e) {
                app.world
                    .insert(e, Counter::default())
                    .map_err(|_| "invalid actor")?;
            }
        }
        app.step()?;
        let frame = peer.project(
            &p,
            cell,
            InterestBudget {
                radius: 1,
                retain: 2,
                entities: 96,
                updates: 32,
            },
            |_| true,
            |e| app.world.get::<Counter>(e).map_or(0, |v| v.steps),
        )?;
        let mut packet = Vec::new();
        metrics.packets += frame.write_to(&mut packet, base.as_ref())?;
        if let Some(client) = &mut base {
            client.apply_delta(packet.as_slice())?;
            if *client != frame {
                return Err("peer diverged".into());
            }
        } else {
            base = Some(StateFrame::read_from(packet.as_slice())?);
        }
        let elapsed = start.elapsed().as_micros() as u64;
        times.push(elapsed);
        let usage = stream.usage();
        if let Some(out) = &mut trace {
            writeln!(
                out,
                "{},{tick},{},{},{},{},{},{},{},{},{},{},{},{},{elapsed}",
                opts.cells,
                cell[0],
                cell[1],
                sources[1].center[0],
                sources[1].center[1],
                app.world.len(),
                report.woke.len(),
                report.slept.len(),
                report.waiting,
                report.deferred,
                report.updated,
                usage.resident_bytes,
                packet.len()
            )?;
        }
        metrics.peak = metrics.peak.max(app.world.len());
        metrics.bytes = metrics.bytes.max(usage.resident_bytes);
        metrics.evictions = usage.evictions;
        metrics.woke += report.woke.len();
        metrics.slept += report.slept.len();
        metrics.updates += report.updated;
        if app.world.len() != p.active_len()
            || usage.resident_bytes > 128 * 4096
            || p.active_len() > 128 * 8
            || report.updated > 2048
        {
            return Err(format!("budget or lifetime failure at tick {tick}").into());
        }
    }
    let bytes = p.checkpoint(&mut app.world, &registry)?;
    metrics.save = bytes.len();
    let restored = catalog(opts.cells)?.restore(&registry, &bytes)?;
    if restored.tick() != p.tick() || restored.actors().ne(p.actors()) {
        return Err("checkpoint mismatch".into());
    }
    let cold = times[0];
    times.remove(0);
    times.sort_unstable();
    let pct = |i| times[(times.len() - 1) * i / 100];
    metrics.p99 = pct(99);
    println!(
        "actors={} ticks={} first_us={cold} p50_us={} p95_us={} p99_us={} max_us={} peak_live={} cache_bytes={} evictions={} wakes={} sleeps={} updates={} wire_bytes={} save_bytes={}",
        opts.cells * 8,
        opts.ticks,
        pct(50),
        pct(95),
        metrics.p99,
        pct(100),
        metrics.peak,
        metrics.bytes,
        metrics.evictions,
        metrics.woke,
        metrics.slept,
        metrics.updates,
        metrics.packets,
        metrics.save
    );
    if opts.p99_us.is_some_and(|limit| metrics.p99 > limit) {
        return Err("p99 exceeded".into());
    }
    Ok(metrics)
}
#[cfg(not(test))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    run(&Options::parse())?;
    Ok(())
}
#[test]
fn streaming_soak() -> Result<(), Box<dyn std::error::Error>> {
    let m = run(&Options {
        cells: 1250,
        ticks: 120,
        p99_us: None,
        trace: None,
    })?;
    assert!(
        m.slept > 0 && m.evictions > 0 && m.woke > m.peak && m.updates > m.woke && m.packets > 0
    );
    Ok(())
}
