//! Submit each input batch to independent hosts before waiting on any one
//! response. Only compare states after every host has acknowledged the batch.
use super::{Client, Document, Reply, Request, Transport, invalid, studio, wire};
use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(clap::Args)]
pub(crate) struct Lab {
    #[arg(long)]
    level: Option<String>,
    /// Use an already built trusted player, without recompiling the workspace.
    #[arg(long)]
    pub(crate) local_player: Option<PathBuf>,
    #[arg(long,default_value_t=2,value_parser=clap::value_parser!(u8).range(1..=8))]
    players: u8,
    #[arg(long,default_value_t=32,value_parser=clap::value_parser!(u32).range(1..=7200))]
    ticks: u32,
    /// Route each seat through a UDP socket in its own game process.
    #[arg(long, conflicts_with = "ssh_host")]
    udp: bool,
    /// Ordered recording paths, one per seat, replacing the shared tape.
    #[arg(long, requires = "udp", conflicts_with = "input")]
    seat_input: Vec<PathBuf>,
    /// Drop each Nth original input datagram before collecting retries.
    #[arg(long,requires="udp",value_parser=clap::value_parser!(u32).range(1..))]
    drop_every: Option<u32>,
    /// Optional existing Studio trial recording. Every peer receives identical events.
    #[arg(long)]
    input: Option<PathBuf>,
    /// Delay input delivery by this many simulation ticks.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u32).range(0..=120))]
    delay: u32,
    /// Inspect up to 32 live instances of this reflected component per tick.
    #[arg(long, requires = "trace")]
    watch_component: Option<String>,
    /// Write per-step JSON Lines with component values, signals and latency.
    #[arg(long)]
    trace: Option<PathBuf>,
    /// Replace the last local host with a game launched through an existing SSH configuration.
    #[arg(long, requires = "remote_player")]
    ssh_host: Option<String>,
    #[arg(long, requires = "ssh_host")]
    remote_player: Option<String>,
    #[arg(long, value_enum, default_value = "auto")]
    transport: Transport,
}
fn schedule(input: Option<&Path>, ticks: u32, delay: u32) -> io::Result<Vec<Vec<wire::Input>>> {
    let batches = studio::TrialBatch::read(input, ticks)?;
    let mut plan = vec![vec![]; ticks as usize];
    let mut cursor = 0;
    for batch in batches {
        if !batch.events.is_empty() {
            let slot = plan
                .get_mut((cursor + delay) as usize)
                .ok_or_else(|| invalid("Delayed input exceeds the recorded duration"))?;
            slot.extend(batch.events);
            if slot.len() > wire::MAX_EVENTS {
                return Err(invalid("Too many inputs at a tick"));
            }
        }
        cursor += batch.steps;
    }
    Ok(plan)
}
fn observe(
    client: &mut Client,
    world: u64,
    name: &str,
) -> io::Result<Vec<wire::objects::Inspector>> {
    let (Reply::Tree { world: reported }, bytes) =
        client.diagnostic(Request::Outliner { world })?
    else {
        return Err(invalid("Missing live object tree"));
    };
    if reported != world {
        return Err(invalid("Stale object tree"));
    }
    let tree = wire::scene::Tree::decode(&bytes, world)?;
    let mut rows = Vec::new();
    for node in tree.live {
        let Some(version) = node.object.components.get(name) else {
            continue;
        };
        let target = wire::objects::Target {
            world,
            component: name.to_owned(),
            object: node.object.id,
            version: *version,
        };
        let (Reply::Inspector { inspector }, _) = client.diagnostic(Request::Inspect {
            target: target.clone(),
            offset: 0,
        })?
        else {
            return Err(invalid("Missing inspector reply"));
        };
        if inspector.target != target {
            return Err(invalid("Unexpected watch target"));
        }
        rows.push(inspector);
        if rows.len() >= 32 {
            break;
        }
    }
    if !rows.is_empty() {
        client.diagnostic(Request::Unsubscribe)?;
    }
    Ok(rows)
}
impl Lab {
    pub(crate) fn needs_local(&self) -> bool {
        self.players > 1 || self.ssh_host.is_none()
    }
    pub(crate) fn run(&self, root: &Path, exe: Option<&Path>) -> io::Result<()> {
        let doc = Document::load(root, self.level.as_deref())?;
        let plan = schedule(self.input.as_deref(), self.ticks, self.delay)?;
        if !self.seat_input.is_empty() && self.seat_input.len() != self.players as usize {
            return Err(invalid(
                "Provide one --seat-input recording for each player",
            ));
        }
        let tapes = self
            .seat_input
            .iter()
            .map(|path| schedule(Some(path), self.ticks, self.delay))
            .collect::<io::Result<Vec<_>>>()?;
        let mut network = self
            .udp
            .then(|| wire::net::Room::bind(self.drop_every.unwrap_or(0)))
            .transpose()?;
        let mut hosts = Vec::new();
        let mut trace = self.trace.as_ref().map(File::create_new).transpose()?;
        for seat in 0..self.players {
            let (mut c, opened) = if let (Some(host), Some(path), true) = (
                &self.ssh_host,
                &self.remote_player,
                seat + 1 == self.players,
            ) {
                Client::remote(&doc, host, path)?
            } else {
                Client::connect(
                    &doc,
                    exe.ok_or_else(|| invalid("Missing local player"))?,
                    self.transport,
                )?
            };
            let Reply::Opened { view } = opened else {
                return Err(invalid("Player did not open"));
            };
            let catalog = c
                .catalog
                .as_ref()
                .ok_or_else(|| invalid("Player does not support diagnostics"))?;
            if let Some(name) = &self.watch_component
                && !catalog.components.contains_key(name)
            {
                return Err(invalid(format!("Unknown watch component {name}")));
            }
            if hosts
                .iter()
                .any(|(other, _): &(Client, u64)| other.catalog != c.catalog)
            {
                return Err(invalid("Peer module catalogs do not match"));
            }
            if let Some(room) = network.as_mut() {
                let (Reply::LabPort { port }, _) = c.diagnostic(Request::JoinLab {
                    port: room.port()?,
                    seat,
                })?
                else {
                    return Err(invalid("Player does not support UDP lab"));
                };
                room.register(port)?;
            }
            hosts.push((c, view.world));
        }
        let mut samples = Vec::with_capacity(plan.len());
        let mut bytes = 0u64;
        let raster = wire::FrameSize::default();
        for (i, mut events) in plan.into_iter().enumerate() {
            let tick = i as u64 + 1;
            let slot = i % wire::SLOTS;
            let dispatch = Instant::now();
            let network_frame = if let Some(room) = network.as_mut() {
                let peers = std::cell::RefCell::new(&mut hosts);
                let frame = room.exchange(
                    tick,
                    |seat| {
                        let input = if tapes.is_empty() {
                            if seat == 0 { events.clone() } else { vec![] }
                        } else {
                            tapes[seat][i].clone()
                        };
                        let (reply, _) =
                            peers.borrow_mut()[seat].0.diagnostic(Request::SendLab {
                                tick,
                                events: input,
                            })?;
                        if !matches!(reply,Reply::LabInput{tick:t,available:true} if t==tick) {
                            return Err(invalid("Unexpected input acknowledgement"));
                        }
                        Ok(())
                    },
                    |seat| {
                        let (reply, _) = peers.borrow_mut()[seat]
                            .0
                            .diagnostic(Request::ReceiveLab { tick })?;
                        match reply {
                            Reply::LabInput { tick: t, available } if t == tick => Ok(available),
                            _ => Err(invalid("Unexpected network acknowledgement")),
                        }
                    },
                )?;
                events.clear();
                Some(frame)
            } else {
                None
            };
            let network_us = dispatch.elapsed().as_micros() as u64;
            let start = Instant::now();
            for (client, _) in &mut hosts {
                client.submit(Request::Step {
                    seq: tick,
                    raster,
                    slot,
                    steps: 1,
                    events: events.clone(),
                    phase_micros: None,
                })?;
            }
            let mut signals = Vec::new();
            for (client, world) in &mut hosts {
                let Some((
                    Reply::Rendered {
                        seq,
                        slot: out,
                        view,
                    },
                    frame,
                )) = client.poll(true)?
                else {
                    return Err(invalid("Missing player frame"));
                };
                if seq != tick || out != slot || view.tick != tick || view.world != *world {
                    return Err(invalid("Peer clock or frame mismatch"));
                }
                super::validate_frame(client.session.shared(), raster, &frame)?;
                bytes += frame.len() as u64;
                signals.push((view.signals, view.dropped));
            }
            let micros = start.elapsed().as_micros() as u64;
            samples.push(micros);
            let mut baseline = None;
            let mut watched = vec![];
            for (index, (client, world)) in hosts.iter_mut().enumerate() {
                let (Reply::Checkpoint { tick: at }, body) =
                    client.diagnostic(Request::Checkpoint { world: *world })?
                else {
                    return Err(invalid("Missing peer checkpoint"));
                };
                if at != tick {
                    return Err(invalid("Checkpoint has stale clock"));
                }
                let digest = xrack_game::save::SceneSave::decode(&body)?.state_digest()?;
                if baseline.replace(digest).is_some_and(|old| old != digest) {
                    return Err(invalid(format!(
                        "Peer {} diverged at tick {tick}",
                        index + 1
                    )));
                }
                if let Some(name) = &self.watch_component {
                    watched.push(observe(client, *world, name)?);
                }
            }
            if let Some(file) = &mut trace {
                serde_json::to_writer(
                    &mut *file,
                    &serde_json::json!({"tick":tick,"inputs":events,"network_inputs":network_frame,"network_us":network_us,"batch_us":micros,"signals":signals,"inspectors":watched,"state":baseline}),
                )?;
                file.write_all(b"\n")?;
            }
        }
        let transports = hosts
            .iter()
            .map(|(c, _)| c.session.transport())
            .collect::<Vec<_>>();
        for (c, _) in &mut hosts {
            c.close()?;
        }
        let slow = samples
            .iter()
            .enumerate()
            .max_by_key(|(_, us)| *us)
            .map(|(idx, _)| idx + 1);
        let cold = samples[0];
        samples.sort_unstable();
        let percentile = |pct: usize| samples[(samples.len() * pct).div_ceil(100) - 1];
        println!(
            "{}",
            serde_json::json!({"level":doc.level,"players":self.players,"ticks":self.ticks,"input_delay_ticks":self.delay,
            "transports":transports,"frame_payload_bytes":bytes,"first_batch_us":cold,"batch_p50_us":percentile(50),"batch_p95_us":percentile(95),"slowest_tick":slow,
            "udp":network.as_ref().map(|room|serde_json::json!({"datagrams":room.datagrams,"dropped":room.dropped,"retries":room.retries})),
            "checkpoints_per_player":self.ticks})
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_delay_preserves_batches_and_rejects_lost_events() -> io::Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        std::fs::write(
            file.path(),
            r#"[{"steps":2,"events":[{"type":"key","key":"K","down":true,"shift":false,"control":false}]},{"steps":1,"events":[]}]"#,
        )?;
        let plan = schedule(Some(file.path()), 3, 2)?;
        assert!(plan[0].is_empty() && plan[1].is_empty());
        assert_eq!(plan[2].len(), 1);
        assert!(schedule(Some(file.path()), 3, 3).is_err());
        Ok(())
    }
}
