//! Standalone project generator. This binary can be copied out of bazel-bin.
use clap::{Parser, Subcommand};
use std::{io, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(
    name = "xrack",
    about = "Create an XRack project from a built-in template"
)]
struct Cli {
    #[command(subcommand)]
    command: Task,
}
#[derive(Subcommand)]
enum Task {
    /// Create a project in a new directory.
    New {
        destination: PathBuf,
        #[arg(short, long, default_value = "basic")]
        template: String,
    },
    /// List the built-in project templates.
    Templates {
        #[arg(long)]
        json: bool,
    },
}

fn run() -> io::Result<()> {
    match Cli::parse().command {
        Task::Templates { json } => println!("{}", xrack_templates::describe(json)?),
        Task::New {
            destination,
            template,
        } => {
            let target = xrack_templates::destination(destination);
            let entry = xrack_templates::create(&target, &template)?;
            println!("Created {} at {}", template, entry.display());
        }
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xrack: {e}");
            ExitCode::FAILURE
        }
    }
}
