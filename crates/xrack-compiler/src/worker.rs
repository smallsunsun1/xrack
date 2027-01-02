//! Singleplex Bazel JSON worker. All request paths are relative to the
//! worker's current execroot. Only the framed response goes to stdout.
use super::rust_emit::BuildSession;
use super::{Args, ExitCode, Parser, run};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

#[derive(Parser)]
struct Startup {
    #[arg(long = "persistent_worker")]
    persistent_worker: bool,
    #[arg(long)]
    worker_stats: bool,
}

fn compile(request: &Value, session: &mut BuildSession, stats: bool) -> Result<String, String> {
    let arguments = request["arguments"].as_array().ok_or("Missing arguments")?;
    let arguments = arguments
        .iter()
        .map(|v| v.as_str().ok_or("Invalid argument"))
        .collect::<Result<Vec<_>, _>>()?;
    let args = Args::try_parse_from(std::iter::once("xrack-codegen").chain(arguments))
        .map_err(|err| err.to_string())?;
    if !args.units.enabled() || !args.restrict_sources || !args.restrict_assets {
        return Err("Worker requires a modular AOT job with declared inputs".into());
    }
    let start = std::time::Instant::now();
    run(args, Some(session)).map_err(|err| err.to_string())?;
    let mut output: String = session
        .compiler
        .warnings()
        .iter()
        .map(|w| format!("warning: {w}\n"))
        .collect();
    if stats {
        let reuse = session.compiler.reuse();
        let counters = json!({
            "total_us": start.elapsed().as_micros(),
            "timings_us": session.compiler.timings_us(),
            "components": reuse.dependencies.len(),
            "syntax_hits": session.compiler.frontend().reused_sources(),
            "semantic_hits": session.compiler.frontend().reused_components().len(),
            "lowering_hits": session.compiler.reused_lowering().len(),
            "optimization_hit": session.compiler.reused_optimization(),
            "component_pass_hits": session.compiler.reused_component_passes().len(),
            "codegen_hits": reuse.reused.len(),
            "formatting_hits": session.formatting_hits,
            "interfaces_changed": reuse.interfaces_changed.len(),
        });
        output.push_str(&format!("XRACK_AOT {counters}\n"));
    }
    Ok(output)
}

fn process(input: impl BufRead, mut output: impl Write, stats: bool) -> io::Result<()> {
    let mut session = BuildSession::default();
    for line in input.lines() {
        let line = line?;
        let request: Value = serde_json::from_str(&line)?;
        let id = request["requestId"].as_i64().unwrap_or_default();
        let (code, message) = match compile(&request, &mut session, stats) {
            Ok(output) => (0, output),
            Err(error) => (1, format!("{error}\n")),
        };
        writeln!(
            output,
            "{}",
            json!({"requestId": id, "exitCode": code, "output": message})
        )?;
        output.flush()?;
    }
    Ok(())
}

pub(super) fn serve() -> ExitCode {
    match process(
        io::stdin().lock(),
        io::stdout().lock(),
        Startup::parse().worker_stats,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Worker transport error: {error}");
            ExitCode::FAILURE
        }
    }
}
