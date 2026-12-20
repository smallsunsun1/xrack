//! Narrow build-time entry point. No preview, UI execution or baking.
mod rust_emit;
use clap::{Parser, ValueEnum};
use rust_emit::{Job, Mode};
use std::{path::PathBuf, process::ExitCode};
use xrack_compiler::CompilerError;

#[derive(Parser)]
struct Args {
    input: String,
    #[command(flatten)]
    units: rust_emit::UnitOptions,
    #[arg(short, long)]
    output: PathBuf,
    #[arg(long, value_enum, default_value_t=Target::Rust)]
    emit: Target,
    #[arg(long)]
    rust_component: Vec<String>,
    #[arg(long)]
    rust_asset_pack: bool,
    #[arg(long, requires = "rust_asset_pack")]
    split_meshes: bool,
    #[arg(long)]
    restrict_assets: bool,
    #[arg(long = "asset")]
    assets: Vec<PathBuf>,
    #[arg(long)]
    restrict_sources: bool,
    #[arg(long = "source")]
    sources: Vec<PathBuf>,
}

#[derive(Clone, Copy, Default, ValueEnum)]
enum Target {
    #[default]
    Rust,
    RustLive,
    RustWidgets,
    RustMeshes,
}

fn run(args: Args) -> Result<(), CompilerError> {
    if args.units.enabled() && !matches!(args.emit, Target::Rust) {
        return Err(CompilerError::Resources(
            "AOT units require --emit rust".into(),
        ));
    }
    let mode = match args.emit {
        Target::RustWidgets => {
            return rust_emit::widgets(&args.input, &args.rust_component, Some(args.output));
        }
        Target::Rust => Mode::Aot,
        Target::RustLive => Mode::Live,
        Target::RustMeshes => Mode::Meshes,
    };
    Job {
        mode,
        input: &args.input,
        output: Some(args.output),
        components: &args.rust_component,
        units: args.units,
        assets: (args.restrict_assets || !args.assets.is_empty()).then_some(args.assets.as_slice()),
        sources: (args.restrict_sources || !args.sources.is_empty())
            .then_some(args.sources.as_slice()),
        pack: args.rust_asset_pack,
        split: args.split_meshes,
    }
    .generate()
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
