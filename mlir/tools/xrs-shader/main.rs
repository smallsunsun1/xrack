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
        Effects,
        Bloom,
        Window,
    }

    #[derive(Clone, Copy, ValueEnum)]
    enum Strategy {
        Fixed,
        Unroll,
        Interior,
        Predicate,
    }
    #[derive(Clone, Copy, ValueEnum)]
    enum Engine {
        Raster,
        Compute,
    }
    #[derive(Parser)]
    #[command(about = "Validate WGSL and export an editable shader through XRS and Naga")]
    struct Args {
        /// Authored WGSL files, in declaration order.
        #[arg(short, long, required = true)]
        input: Vec<PathBuf>,
        #[arg(long, value_enum, default_value = "library")]
        kind: Kind,
        /// Neighborhood backend for a chain of same-size RGBA16Float effects.
        #[arg(long, value_enum)]
        engine: Option<Engine>,
        /// Specialize all neighborhood stages for strength 1.
        #[arg(long, requires = "engine")]
        full_strength: bool,
        /// XY values for scene_effect_parameters(), repeated in input order.
        #[arg(long, allow_hyphen_values = true)]
        offset: Vec<String>,
        #[arg(long, default_value_t = 256)]
        lanes: u32,
        #[arg(long, default_value_t = 16384)]
        shared_bytes: u32,
        /// Emulate Metal half-float stores at removed RGBA16Float boundaries.
        #[arg(long)]
        metal: bool,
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
        /// Compute entry containing the signed 2-D window.
        #[arg(long)]
        entry: Option<String>,
        /// Specialization hint. The original loop handles other values.
        #[arg(long,value_parser=clap::value_parser!(u8).range(1..4))]
        radius: Option<u8>,
        #[arg(long, value_enum)]
        strategy: Option<Strategy>,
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
    if !matches!(args.kind, Kind::Window)
        && (args.radius.is_some() || args.entry.is_some() || args.strategy.is_some())
    {
        return Err("window options require --kind window".into());
    }
    let base = std::env::var_os("BUILD_WORKING_DIRECTORY")
        .map(PathBuf::from)
        .unwrap_or_default();
    let read =
        |p: &Path| fs::read_to_string(base.join(p)).map_err(|e| format!("{}: {e}", p.display()));
    let inputs = args
        .input
        .iter()
        .map(|p| read(p))
        .collect::<Result<Vec<_>, _>>()?;
    let names: Vec<_> = args.function.iter().map(String::as_str).collect();
    let dump = matches!(args.emit, Emit::Before | Emit::After);
    if !args.offset.is_empty() && (args.engine.is_none() || args.offset.len() != inputs.len()) {
        return Err("pass one --offset x,y per input and select an --engine".into());
    }
    if (args.metal || args.engine.is_some()) && !matches!(args.kind, Kind::Effects) {
        return Err("--metal and --engine require --kind effects".into());
    }
    if matches!(args.kind, Kind::Effects) {
        use xrack_core::scene_effect::{
            DepthInput, ShaderTextureKinds, effect_uniform_fields, shader,
        };
        if !names.is_empty() || !(2..=8).contains(&inputs.len()) {
            return Err("effects requires 2 to 8 scene_effect files without --function".into());
        }
        let effects = inputs
            .iter()
            .zip(&args.input)
            .enumerate()
            .map(|(i, (source, path))| {
                if !effect_uniform_fields(source).is_empty() {
                    return Err("named uniforms cannot be fused".into());
                }
                let module = shader(source, DepthInput::None, 0, 0, ShaderTextureKinds::PLANAR);
                if args.engine.is_some() {
                    let pair = if let Some(text) = args.offset.get(i) {
                        let (a, b) = text.split_once(',').ok_or("expected --offset x,y")?;
                        let num = |v: &str| v.parse::<f32>().map_err(|e| e.to_string());
                        [num(a)?, num(b)?]
                    } else {
                        [0.; 2]
                    };
                    naga_ir::PointEffect::parse_neighborhood(&module, pair).map(|p| {
                        if args.full_strength {
                            p.full_strength()
                        } else {
                            p
                        }
                    })
                } else {
                    naga_ir::PointEffect::parse(&module)
                }
                .map_err(|e| format!("{}: {e}", path.display()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let stages = effects.iter().collect::<Vec<_>>();
        let program = if let Some(engine) = args.engine {
            use naga_ir::{NeighborhoodPath, TileLimit};
            let path = match engine {
                Engine::Compute => NeighborhoodPath::Compute,
                Engine::Raster => NeighborhoodPath::Raster,
            };
            let p = naga_ir::compile_neighborhood(
                &stages,
                TileLimit {
                    lanes: args.lanes,
                    bytes: args.shared_bytes,
                },
                path,
                args.metal,
                dump,
            )?;
            eprintln!(
                "engine={path:?} group={:?} shared={} barriers={} replay_work={}",
                p.group, p.shared_bytes, p.barriers, p.replay_work
            );
            naga_ir::FusedEffects {
                module: p.module,
                before: p.before,
                after: p.after,
            }
        } else {
            naga_ir::fuse_effects(&stages, args.metal, dump)?
        };
        match args.emit {
            Emit::Before => print!("{}", program.before),
            Emit::After => print!("{}", program.after),
            Emit::Naga => println!("{:#?}", program.module),
            Emit::Wgsl => print!("{}", naga_ir::write_wgsl(&program.module)?.source),
        }
        return Ok(());
    }
    let src = inputs.join("\n");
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
        Kind::Library | Kind::Effects => {}
        Kind::Window => {
            use naga_ir::WindowPass;
            let pass = match args.strategy.unwrap_or(Strategy::Unroll) {
                Strategy::Fixed => WindowPass::Fixed,
                Strategy::Unroll => WindowPass::Unroll,
                Strategy::Interior => WindowPass::Interior,
                Strategy::Predicate => WindowPass::Predicate,
            };
            let program = naga_ir::specialize_window(
                &module,
                args.entry.as_deref().ok_or("window requires --entry")?,
                args.radius.ok_or("window requires --radius")?.into(),
                pass,
                dump,
            )?;
            module = program.module;
            ir.push((program.before, program.after));
        }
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
                return Err(
                    "select --function or a display, bloom or window pipeline to emit MLIR".into(),
                );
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
