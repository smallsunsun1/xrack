//! Offline WGSL authoring and inspection. Never loads a device or driver.
#[cfg(not(xrs_wgsl))]
fn main() -> Result<(), String> {
    Err("build xrs-shader with --config=xrs-wgsl".into())
}
#[cfg(xrs_wgsl)]
fn main() -> Result<(), String> {
    use clap::{Parser, ValueEnum};
    use std::{
        fs,
        path::{Path, PathBuf},
    };
    use xrg_plans::graph::{naga_ir, pixels, tiles::Chain};

    #[derive(Clone, Copy, ValueEnum)]
    enum Emit {
        Wgsl,
        Before,
        After,
        Naga,
    }
    #[derive(Clone, Copy, ValueEnum)]
    enum Kind {
        Library,
        Display,
        Bloom,
    }
    #[derive(Parser)]
    #[command(about = "Validate WGSL and export an editable shader through XRS and Naga")]
    struct Args {
        /// Authored WGSL files, in declaration order.
        #[arg(short, long, required = true)]
        input: Vec<PathBuf>,
        #[arg(long, value_enum, default_value = "library")]
        kind: Kind,
        /// Optional file implementing xrs_grade(vec4f) -> vec4f for display.
        #[arg(long)]
        grade: Option<PathBuf>,
        /// Scalar functions to optimize. All other helpers remain authored.
        #[arg(short, long, value_delimiter = ',')]
        function: Vec<String>,
        /// Display feature bits for bloom (1), LUT (2) and flare (4).
        #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u8).range(0..8))]
        mode: u8,
        /// Use high quality reduction for Bloom.
        #[arg(long)]
        high: bool,
        #[arg(long, value_enum, default_value = "wgsl")]
        emit: Emit,
    }
    let args = Args::parse();
    if args.grade.is_some() && !matches!(args.kind, Kind::Display)
        || args.mode != 0 && !matches!(args.kind, Kind::Display)
        || args.high && !matches!(args.kind, Kind::Bloom)
    {
        return Err("check --grade / --mode (display) or --high (bloom)".into());
    }
    let base = std::env::var_os("BUILD_WORKING_DIRECTORY")
        .map(PathBuf::from)
        .unwrap_or_default();
    let read =
        |p: &Path| fs::read_to_string(base.join(p)).map_err(|e| format!("{}: {e}", p.display()));
    let src = args
        .input
        .iter()
        .map(|p| read(p))
        .collect::<Result<Vec<_>, _>>()?
        .join("\n");
    let names: Vec<_> = args.function.iter().map(String::as_str).collect();
    let dump = matches!(args.emit, Emit::Before | Emit::After);
    let (mut module, program) = if let Some(file) = args.grade {
        naga_ir::grade_library(&src, &read(&file)?, &names, dump)?
    } else {
        let mut m = naga_ir::parse_wgsl(&src)?;
        let program = if names.is_empty() {
            None
        } else {
            let f = naga_ir::compile_wgsl(&m, &names, dump)?;
            m = f.link(m)?;
            Some(f)
        };
        (m, program)
    };
    let mut ir = Vec::new();
    if let Some(f) = program {
        ir.push((f.before().to_owned(), f.after().to_owned()));
    }
    match args.kind {
        Kind::Library => {}
        Kind::Display => {
            let p = pixels::tone_map(&module, args.mode.into(), pixels::Pipeline::Fuse, dump)?;
            p.validate_display(args.mode.into())?;
            module = p.module;
            ir.push((p.before, p.after));
        }
        Kind::Bloom => {
            let p = naga_ir::tiles(Chain::bloom(args.high, true), 128, 16384, &module, dump)?;
            module = p.shader;
            ir.push((p.before, p.after));
        }
    }
    match args.emit {
        Emit::Wgsl => {
            let wgsl = naga_ir::write_wgsl(&module)?;
            for (input, output) in wgsl.entries {
                if input != output {
                    eprintln!("entry {input} -> {output}");
                }
            }
            print!("{}", wgsl.source);
        }
        Emit::Naga => println!("{module:#?}"),
        Emit::Before | Emit::After => {
            if ir.is_empty() {
                return Err("select --function or a display/bloom pipeline to emit MLIR".into());
            }
            for (before, after) in ir {
                println!(
                    "{}",
                    if matches!(args.emit, Emit::Before) {
                        before
                    } else {
                        after
                    }
                );
            }
        }
    }
    Ok(())
}
