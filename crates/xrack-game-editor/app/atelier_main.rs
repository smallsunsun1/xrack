mod atelier;
use clap::Parser;

#[derive(Parser)]
#[command(
    name = "xrack-atelier",
    about = "Edit and bake XRack effects, sprite rigs and streamed tile worlds"
)]
struct Cli {
    #[command(flatten)]
    options: atelier::Options,
}
fn main() -> std::process::ExitCode {
    match atelier::run(&Cli::parse().options) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}
