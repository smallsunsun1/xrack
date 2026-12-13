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
}

fn main() -> Result<(), String> {
    let options = Options::parse();
    let (ui, _session) = if let Some(port) = options.host {
        ironwood_game::host(options.uhd, port).map_err(|e| e.to_string())?
    } else if let Some(port) = options.watch {
        ironwood_game::watch(options.uhd, port).map_err(|e| e.to_string())?
    } else {
        ironwood_game::launch(options.uhd)
    };
    xrack_platform_winit::run(ui)
}
