use clap::Parser;
use std::{io, net::SocketAddr, time::Duration};
use xrack_game::network::room::{motion_room, step_motion};

#[derive(Parser)]
struct Options {
    /// Trusted client certificate permissions, required for reconnect identity.
    #[arg(long, requires = "tls_dir")]
    accounts: Option<std::path::PathBuf>,
    /// Share authenticated player checkpoints with local room processes.
    /// Releases the actor immediately on disconnect, overriding resume-seconds.
    #[arg(long, requires = "accounts")]
    handoff_dir: Option<std::path::PathBuf>,
    /// Run the checkpoint service instead of a simulation. Use a dedicated room ACL.
    #[arg(long,requires_all=["accounts","handoff_dir"],conflicts_with_all=["upstream","region_size"])]
    coordinator: bool,
    /// Connect this simulation to a coordinator. Use a separate client identity.
    #[arg(long,requires_all=["accounts","room_identity"],conflicts_with="handoff_dir")]
    upstream: Vec<SocketAddr>,
    /// Nonzero cluster identifier. Required with three upstreams or a replica ID.
    #[arg(long)]
    cluster_id: Option<u64>,
    /// Fixed checkpoint member ordinal in the range 1 through 3.
    #[arg(long,requires_all=["cluster_id","coordinator"],value_parser=clap::value_parser!(u8).range(1..=3))]
    replica_id: Option<u8>,
    #[arg(long, requires = "upstream")]
    room_identity: Option<std::path::PathBuf>,
    #[arg(long, requires = "upstream")]
    upstream_name: Option<String>,
    /// Keep the disconnected actor for up to this many seconds.
    #[arg(long, default_value_t = 30)]
    resume_seconds: u32,
    /// Region width in motion units. Omit for a single global scene.
    #[arg(long)]
    region_size: Option<i64>,
    #[arg(long, default_value_t = 1)]
    region_radius: u32,
    /// TLS identity directory containing ca.pem, cert.pem and key.pem.
    #[arg(long)]
    tls_dir: Option<std::path::PathBuf>,
    /// Use mutual TLS or an authenticated tunnel for remote access.
    #[arg(long, default_value = "127.0.0.1:47030")]
    listen: SocketAddr,
    #[arg(long, default_value_t = 32)]
    players: usize,
    #[arg(long,default_value_t=30,value_parser=clap::value_parser!(u32).range(1..=240))]
    hz: u32,
    /// Exit after this many steps. Omit for a persistent server.
    #[arg(long)]
    ticks: Option<u64>,
}
fn main() -> io::Result<()> {
    let opt = Options::parse();
    if opt.cluster_id == Some(0)
        || (opt.coordinator && opt.cluster_id.is_some() != opt.replica_id.is_some())
        || (!opt.coordinator
            && !matches!(
                (opt.upstream.len(), opt.cluster_id),
                (0 | 1, None) | (3, Some(_))
            ))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "use one standalone upstream or three ordered upstreams with a nonzero cluster ID",
        ));
    }
    let dt = Duration::from_secs_f64(1. / f64::from(opt.hz));
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(async {
            use xrack_game::{
                network::room::{Coordinator, Position},
                transport::{Accounts, Identity},
            };
            if opt.coordinator {
                let missing = || {
                    io::Error::other(
                        "missing coordinator identity, account policy or state directory",
                    )
                };
                if let (Some(cluster), Some(ordinal)) = (opt.cluster_id, opt.replica_id) {
                    let mut server = xrack_game::network::room::Replica::<Position>::bind(
                        opt.listen,
                        opt.players,
                        opt.handoff_dir.as_deref().ok_or_else(missing)?,
                        Identity::load(opt.tls_dir.as_deref().ok_or_else(missing)?)?,
                        Accounts::load(opt.accounts.as_deref().ok_or_else(missing)?)?,
                        cluster,
                        ordinal,
                    )
                    .await?;
                    println!(
                        "XRack checkpoint replica {ordinal} on {}",
                        server.address()?
                    );
                    return poll_service(|| server.poll(), opt.ticks).await;
                }
                let mut server = Coordinator::<Position>::bind(
                    opt.listen,
                    opt.players,
                    opt.handoff_dir.as_deref().ok_or_else(missing)?,
                    Identity::load(opt.tls_dir.as_deref().ok_or_else(missing)?)?,
                    Accounts::load(opt.accounts.as_deref().ok_or_else(missing)?)?,
                )
                .await?;
                println!("XRack checkpoint authority on {}", server.address()?);
                return poll_service(|| server.poll(), opt.ticks).await;
            }
            let mut room = motion_room(opt.listen, opt.players, dt).await?;
            if let Some(dir) = &opt.tls_dir {
                room = room.require_tls(xrack_game::transport::Identity::load(dir)?)?;
            }
            if let Some(path) = opt.accounts {
                room = room.restrict(
                    xrack_game::transport::Accounts::load(&path)?,
                    u64::from(opt.resume_seconds) * u64::from(opt.hz),
                )?;
            }
            if let Some(dir) = opt.handoff_dir {
                room = room.handoff::<xrack_game::network::room::Position>(&dir)?;
            }
            if !opt.upstream.is_empty() {
                let identity = Identity::load(
                    opt.room_identity
                        .as_deref()
                        .ok_or_else(|| io::Error::other("room identity required"))?,
                )?;
                room = if let Some(cluster) = opt.cluster_id {
                    let endpoints = opt
                        .upstream
                        .try_into()
                        .map_err(|_| io::Error::other("three checkpoint members required"))?;
                    room.replicated_handoff::<Position>(
                        cluster,
                        endpoints,
                        identity,
                        opt.upstream_name.as_deref(),
                    )
                    .await?
                } else {
                    room.remote_handoff::<Position>(
                        opt.upstream[0],
                        identity,
                        opt.upstream_name.as_deref(),
                    )
                    .await?
                };
            }
            if let Some(edge) = opt.region_size {
                use xrack_game::network::room::{Position, Regions};
                room = room.regions(Regions {
                    edge,
                    radius: opt.region_radius,
                    retain: opt.region_radius.saturating_add(1),
                    position: |w, e| w.get::<Position>(e).map(|p| p.0),
                })?;
            }
            println!("XRack motion room on {}", room.address()?);
            let mut clock = tokio::time::interval(dt);
            clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            while opt.ticks.is_none_or(|limit| room.tick() < limit) {
                clock.tick().await;
                step_motion(&mut room)?;
            }
            Ok(())
        })
}

async fn poll_service(
    mut poll: impl FnMut() -> io::Result<()>,
    limit: Option<u64>,
) -> io::Result<()> {
    let mut tick = 0;
    while limit.is_none_or(|n| tick < n) {
        poll()?;
        tick += 1;
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    Ok(())
}
