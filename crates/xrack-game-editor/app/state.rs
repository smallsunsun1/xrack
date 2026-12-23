//! Standalone state server and diagnostic client. Credentials and seat
//! assignments are external host inputs, never assets in an export.
use super::studio;
use std::{
    io,
    net::SocketAddr,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(clap::Args)]
pub(super) struct Serve {
    #[arg(long)]
    project: PathBuf,
    /// Stable scene name. Defaults to the project's entry scene.
    #[arg(long)]
    level: Option<String>,
    /// Use installed content without resolving workspace changes.
    #[cfg(not(feature = "bazel_headless"))]
    #[arg(long)]
    installed: bool,
    #[arg(long, default_value = "127.0.0.1:0")]
    address: SocketAddr,
    /// Stop after this many steps. Zero runs until the host exits.
    #[arg(long, default_value_t = 0)]
    ticks: u64,
    /// Directory with server cert.pem, key.pem and ca.pem. Required off loopback.
    #[arg(long,requires_all=["accounts","seats"])]
    tls_dir: Option<PathBuf>,
    /// Trusted certificate, ID and role table.
    #[arg(long, requires = "tls_dir")]
    accounts: Option<PathBuf>,
    /// Deployment JSON array of {account, owner} player seats.
    #[arg(long, requires = "tls_dir")]
    seats: Option<PathBuf>,
    /// Send changes every N simulation ticks.
    #[arg(long, default_value_t = 1)]
    delta_ticks: u64,
    /// Refresh the complete baseline after N simulation ticks.
    #[arg(long, default_value_t = 250)]
    full_ticks: u64,
    /// Release input if the client does not renew its sample within N ticks.
    #[arg(long, default_value_t = 50)]
    input_timeout: u64,
}

enum Source {
    #[cfg(not(feature = "bazel_headless"))]
    Workspace,
    Installed,
}

impl Serve {
    fn source(&self) -> Source {
        #[cfg(not(feature = "bazel_headless"))]
        if !self.installed {
            return Source::Workspace;
        }
        Source::Installed
    }

    pub(super) async fn run(&self, profile: studio::GameProfile) -> io::Result<()> {
        let access = match (&self.tls_dir, &self.accounts, &self.seats) {
            (None, None, None) => None,
            (Some(tls), Some(accounts), Some(seats)) => {
                Some(studio::StateAccess::load(tls, accounts, seats)?)
            }
            _ => return Err(io::Error::other("Specify TLS, accounts and seats together")),
        };
        let timing = studio::StateTiming {
            delta_ticks: self.delta_ticks,
            full_ticks: self.full_ticks,
            input_timeout: self.input_timeout,
        };
        let config = studio::StateConfig { access, timing };
        let mut server = match self.source() {
            #[cfg(not(feature = "bazel_headless"))]
            Source::Workspace => {
                studio::StateServer::open_with(
                    &self.project,
                    self.level.as_deref(),
                    self.address,
                    profile,
                    config,
                )
                .await?
            }
            Source::Installed => {
                studio::StateServer::open_installed(
                    &self.project,
                    self.level.as_deref(),
                    self.address,
                    profile,
                    config,
                )
                .await?
            }
        };
        println!(
            "{}",
            serde_json::json!({"address":server.address()?,"authenticated":server.authenticated(),"timing":timing})
        );
        let mut clock = tokio::time::interval(studio::play::STEP);
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut ticks = 0u64;
        while self.ticks == 0 || ticks < self.ticks {
            clock.tick().await;
            server.step()?;
            ticks += 1;
        }
        Ok(())
    }
}

#[derive(clap::Args)]
pub(super) struct Read {
    #[arg(long)]
    address: SocketAddr,
    /// Number of projected frames, counted after any command.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u32).range(1..=7200))]
    frames: u32,
    /// Directory with client cert.pem, key.pem and ca.pem.
    #[arg(long)]
    tls_dir: Option<PathBuf>,
    /// DNS name from the server certificate. Defaults to the address IP.
    #[arg(long, requires = "tls_dir")]
    server_name: Option<String>,
    /// Submit one complete input sample as JSON after receiving the baseline.
    #[arg(long, conflicts_with = "edits")]
    input: Option<String>,
    /// Submit a JSON array of conditional field writes as one transaction.
    #[arg(long)]
    edits: Option<String>,
}

impl Read {
    pub(super) async fn run(&self) -> io::Result<()> {
        let mut client = if let Some(tls) = &self.tls_dir {
            studio::StateClient::connect_tls(
                self.address,
                xrack_game::transport::Identity::load(tls)?,
                self.server_name.as_deref(),
            )
            .await?
        } else {
            studio::StateClient::connect(self.address).await?
        };
        let mut remaining = self.frames as usize;
        let mut submitted = false;
        let mut reply = None;
        let mut wait = Instant::now();
        loop {
            let count = client.poll()?;
            if count != 0 && (!submitted || reply.is_some()) {
                wait = Instant::now();
            }
            if !submitted
                && client.state().is_some()
                && (self.input.is_some() || self.edits.is_some())
            {
                if let Some(input) = &self.input {
                    client.input(serde_json::from_str(input)?)?;
                } else if let Some(edits) = &self.edits {
                    client.request_edits(serde_json::from_str(edits)?)?;
                }
                submitted = true;
            } else {
                if !submitted || reply.is_some() {
                    remaining = remaining.saturating_sub(count);
                } else if let Some(receipt) = client.reply() {
                    // The same poll can contain frames already in transit
                    // when the client submitted the command. Only count a
                    // frame after the server's processing boundary.
                    if client
                        .state()
                        .is_some_and(|frame| frame.tick() > receipt.boundary)
                    {
                        remaining -= 1;
                    }
                    reply = Some(receipt);
                    wait = Instant::now();
                }
            }
            if remaining == 0 {
                break;
            }
            if wait.elapsed() > Duration::from_secs(5) {
                return Err(io::Error::other(
                    "No state or acknowledgement received for 5 seconds",
                ));
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        let frame = client
            .state()
            .ok_or_else(|| io::Error::other("Missing state baseline"))?;
        println!(
            "{}",
            serde_json::json!({
                "owner":client.owner(),"tick":frame.tick(),"stream":frame.stream(),"timing":client.timing(),
                "traffic":client.traffic(),"reply":reply,"rows":frame.iter().collect::<Vec<_>>()
            })
        );
        if reply.is_some_and(|r| r.status != studio::StateStatus::Accepted) {
            return Err(io::Error::other("Server refused the state command"));
        }
        Ok(())
    }
}
