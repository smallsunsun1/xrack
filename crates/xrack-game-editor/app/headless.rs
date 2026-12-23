//! Installed gameplay sessions without Studio, a display or a GPU adapter.
mod state;
use clap::Parser;
use std::io;
use xrack_game_editor as studio;

#[derive(Parser)]
#[command(
    name = "xrack-state",
    about = "Host installed XRack content or inspect a state stream"
)]
enum Task {
    /// Serve an installed content directory using the native fixed clock.
    ServeState(state::Serve),
    /// Inspect the visible state and optionally submit one command.
    ReadState(state::Read),
}

fn main() -> io::Result<()> {
    let task = Task::parse();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            match task {
                Task::ServeState(options) => options.run(studio::GameProfile::new()?).await,
                Task::ReadState(options) => options.run().await,
            }
        })
}
