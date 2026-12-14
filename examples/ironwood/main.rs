use clap::Parser;

#[derive(Parser)]
struct Options {
    /// Render at 3840 by 2160 in full screen.
    #[arg(long = "4k")]
    uhd: bool,
    /// Wait for a single spectator on the loopback interface before starting.
    #[arg(long, conflicts_with = "watch")]
    host: Option<u16>,
    /// Watch a local match from its first tick.
    #[arg(long)]
    watch: Option<u16>,
    /// Start a reproducible match with this seed.
    #[arg(long,conflicts_with_all=["watch","resume","replay"])]
    seed: Option<u64>,
    /// Create a new command recording without overwriting an existing file.
    #[arg(long,conflicts_with_all=["watch","resume","replay"])]
    record: Option<std::path::PathBuf>,
    /// Play a recording at the simulation rate.
    #[arg(long,conflicts_with_all=["watch","host","resume"])]
    replay: Option<std::path::PathBuf>,
    /// Rebuild a match up to the final recorded event and take control.
    #[arg(long,conflicts_with_all=["watch","host"])]
    resume: Option<std::path::PathBuf>,
}

fn main() -> Result<(), String> {
    let options = Options::parse();
    let (ui, _session) = if let Some(path) = options.replay {
        ironwood_game::replay(options.uhd, &path)
    } else if let Some(path) = options.resume {
        ironwood_game::resume(options.uhd, &path)
    } else if let Some(port) = options.watch {
        ironwood_game::watch(options.uhd, port)
    } else {
        ironwood_game::play(
            options.uhd,
            options.host,
            options.seed,
            options.record.as_deref(),
        )
    }
    .map_err(|e| e.to_string())?;
    xrack_platform_winit::run(ui)
}
