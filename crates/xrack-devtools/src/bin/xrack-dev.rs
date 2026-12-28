use clap::{Arg, ArgAction, Command};
use serde_json::json;
use std::{path::PathBuf, process::ExitCode};
use xrack_devtools::{Access, OPERATIONS, Operation, Workspace};

fn command() -> Command {
    let mut cli = Command::new("xrack-dev")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Inspect XRack workspaces and opt-in development sessions")
        .arg(
            Arg::new("tasks")
                .long("tasks")
                .global(true)
                .value_parser(clap::value_parser!(PathBuf))
                .help("Explicitly trust this local task registry for this invocation"),
        )
        .arg(
            Arg::new("allow-control")
                .long("allow-control")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Allow opt-in UI input"),
        )
        .arg(
            Arg::new("allow-edit")
                .long("allow-edit")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Allow approval-gated draft operations"),
        )
        .subcommand_required(true)
        .arg(
            Arg::new("workspace")
                .long("workspace")
                .global(true)
                .value_parser(clap::value_parser!(PathBuf))
                .default_value("."),
        )
        .arg(
            Arg::new("json")
                .long("json")
                .global(true)
                .action(ArgAction::SetTrue),
        );
    let groups: std::collections::BTreeSet<_> = OPERATIONS.iter().map(|d| d.group).collect();
    for group in groups {
        let mut parent = Command::new(group).subcommand_required(true);
        for desc in OPERATIONS.iter().filter(|d| d.group == group) {
            let mut sub = Command::new(desc.verb).about(desc.description);
            for p in desc.parameters {
                sub = sub.arg(
                    Arg::new(p.key)
                        .long(p.flag)
                        .required(p.required)
                        .allow_hyphen_values(p.signed_vector())
                        .help(p.help),
                );
            }
            parent = parent.subcommand(sub);
        }
        cli = cli.subcommand(parent);
    }
    cli
}

fn main() -> ExitCode {
    let as_json = std::env::args_os().any(|a| a == "--json");
    let matches = match command().try_get_matches() {
        Ok(m) => m,
        Err(e) if as_json && e.use_stderr() => {
            println!(
                "{}",
                json!({"ok":false,"error":{"code":"INVALID_ARGUMENT","message":e.to_string()}})
            );
            return ExitCode::from(2);
        }
        Err(e) => e.exit(),
    };
    let Some((group, verbs)) = matches.subcommand() else {
        return ExitCode::from(2);
    };
    let Some((verb, args)) = verbs.subcommand() else {
        return ExitCode::from(2);
    };
    let Some(desc) = OPERATIONS
        .iter()
        .find(|d| d.group == group && d.verb == verb)
    else {
        return ExitCode::from(2);
    };
    let Some(path) = matches.get_one::<PathBuf>("workspace") else {
        return ExitCode::from(2);
    };
    let mut input = json!({});
    for p in desc.parameters {
        if let Some(value) = args.get_one::<String>(p.key) {
            match p.parse_cli(value) {
                Ok(v) => input[p.key] = v,
                Err(e) => {
                    if as_json {
                        println!(
                            "{}",
                            json!({"ok":false,"error":{"code":e.code,"message":e.message}})
                        );
                    } else {
                        eprintln!("{}", e.message);
                    }
                    return ExitCode::from(e.exit);
                }
            }
        }
    }
    let workspace = match Workspace::open(path)
        .and_then(|w| w.with_tasks(matches.get_one::<PathBuf>("tasks").map(PathBuf::as_path)))
    {
        Ok(w) => w.with_access(Access {
            control: matches.get_flag("allow-control"),
            edit: matches.get_flag("allow-edit"),
        }),
        Err(e) => {
            if as_json {
                println!(
                    "{}",
                    json!({"ok":false,"error":{"code":e.code,"message":e.message}})
                );
            } else {
                eprintln!("{}: {}", e.code, e.message);
            }
            return ExitCode::from(e.exit);
        }
    };
    let outcome = workspace.execute(desc, &input, "cli");
    let value = outcome.value;
    if as_json {
        println!("{value}");
    } else if let Some(error) = value.get("error") {
        eprintln!(
            "{}: {}",
            error["code"].as_str().unwrap_or("ERROR"),
            error["message"].as_str().unwrap_or_default()
        );
    } else if desc.op == Operation::Check {
        let data = &value["data"];
        if let Some(rows) = data["diagnostics"].as_array() {
            for row in rows {
                let pos = &row["range"]["start"];
                println!(
                    "{}:{}:{}: {} [{}] {}",
                    row["path"].as_str().unwrap_or_default(),
                    pos["line"].as_u64().unwrap_or(0) + 1,
                    pos["character"].as_u64().unwrap_or(0) + 1,
                    row["severity"].as_str().unwrap_or_default(),
                    row["code"].as_str().unwrap_or_default(),
                    row["message"].as_str().unwrap_or_default()
                );
            }
        }
        let summary = &data["summary"];
        println!(
            "{} file(s), {} error(s), {} warning(s){}",
            summary["files"],
            summary["errors"],
            summary["warnings"],
            if data["truncated"] == true {
                " (truncated)"
            } else {
                ""
            }
        );
    } else {
        println!("{:#}", value["data"]);
    }
    ExitCode::from(outcome.exit)
}
