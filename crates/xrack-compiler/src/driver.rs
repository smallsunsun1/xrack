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
    #[arg(long)]
    split_meshes: bool,
    #[command(flatten)]
    external: rust_emit::ExternalOptions,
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

fn run(args: Args, session: Option<&mut rust_emit::BuildSession>) -> Result<(), CompilerError> {
    if args.external.rust_external_assets && !matches!(args.emit, Target::Rust | Target::RustMeshes)
    {
        return Err(CompilerError::Resources(
            "external assets require native Rust or mesh output".into(),
        ));
    }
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
    let job = Job {
        mode,
        input: &args.input,
        output: Some(args.output),
        components: &args.rust_component,
        units: args.units,
        assets: (args.restrict_assets || !args.assets.is_empty()).then_some(args.assets.as_slice()),
        sources: (args.restrict_sources || !args.sources.is_empty())
            .then_some(args.sources.as_slice()),
        pack: args.rust_asset_pack,
        external: args.external,
        split: args.split_meshes,
    };
    match session {
        Some(session) => job.generate_in(session),
        None => job.generate(),
    }
}

mod worker;

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|arg| arg == "--persistent_worker") {
        return worker::serve();
    }
    let args = match args.as_slice() {
        [file] if file.starts_with('@') => match std::fs::read_to_string(&file[1..]) {
            Ok(text) => text.lines().map(str::to_owned).collect(),
            Err(err) => {
                eprintln!("{file}: {err}");
                return ExitCode::FAILURE;
            }
        },
        _ => args,
    };
    match run(
        Args::parse_from(std::iter::once("xrack-codegen".to_owned()).chain(args)),
        None,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
