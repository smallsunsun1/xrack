mod bake_cli;
mod ui_test_cli;

use clap::{Parser, ValueEnum};
use proc_macro2::{Group, Ident, Spacing, TokenStream, TokenTree};
use std::{fs, io, path::PathBuf, process::ExitCode};
use xrack_compiler::{
    CompilerError, MobileBindings, anchor_warning_messages, check_document,
    compile_cargo_with_warnings, export_mlir, export_mlir_to, generate_document,
    generate_live_document, mlir, parse, parse_document, semantic,
};

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum Emit {
    #[default]
    Rust,
    /// Compile a split mesh manifest to a standalone Rust resource library.
    RustMeshes,
    /// Generate the Rust API backed by the development interpreter and file watcher.
    RustLive,
    /// Describe public host properties, callbacks, and custom types as JSON.
    Interface,
    /// Generate a typed API for the Kotlin mobile SDK.
    Kotlin,
    /// Generate a typed API for the Swift mobile SDK.
    Swift,
    /// Print verified, optimized MLIR for loading at runtime.
    Mlir,
    /// Package the UI library, source inputs and runtime artifacts into a new directory.
    Package,
    /// Generate portable MLIR, a host interface and a resource tree for app packaging.
    RuntimeBundle,
    /// Bake a SceneView3D lightmap atlas and an importable XRack module.
    Lightmaps,
    /// Rebuild a lightmap atlas and module from a samples.xrlm file.
    LightmapsFromSamples,
    /// Pack selected PNG tile regions into one atlas from a JSON manifest.
    TileAtlas,
    /// Read a native Tiled map or tileset as stage importer JSON.
    TiledXml,
    /// Check stage reachability from a JSON grid with portal and switch links.
    StageRoute,
    /// Print the lowered MLIR before native verification and optimization.
    MlirRaw,
    /// Report source-linked paint, binding and row cache decisions as JSON.
    UpdatePlan,
    /// Print the syntax tree for this file.
    Ast,
    /// Print the resolved and typed frontend representation.
    Hir,
    /// Read editor buffers as JSON on stdin and emit snapshot host source.
    Preview,
    /// Read saved source buffers as JSON on stdin and emit optimized MLIR and source paths.
    LiveModule,
    /// Run a declarative UI test with the interpreter and print a JSON report.
    UiTest,
    /// Generate a Rust test with a compiled component for the same scenario.
    UiTestRust,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum MobileLanguage {
    Kotlin,
    Swift,
}

impl MobileLanguage {
    fn bindings(self, package: Option<&str>) -> MobileBindings {
        match self {
            Self::Kotlin => MobileBindings::Kotlin(package.unwrap_or("dev.xrack.generated").into()),
            Self::Swift => MobileBindings::Swift,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "xrackc",
    version,
    about = "Compile XRack UI files with ANTLR4 and MLIR"
)]
struct Args {
    /// Source .xr file, UI test scenario, or offline lightmap samples.
    #[arg(value_name = "INPUT")]
    input: String,

    /// Output format.
    #[arg(long, value_enum, default_value_t)]
    emit: Emit,

    #[command(flatten)]
    bake: bake_cli::Arguments,

    /// Verify the input and its resources.
    #[arg(long)]
    check: bool,

    /// Write to a file instead of stdout.
    #[arg(short, long, value_name = "FILE")]
    output: Option<PathBuf>,

    /// Put binary resources in FILE.bin for compile-time inclusion by --emit rust.
    #[arg(long, requires="output", conflicts_with_all=["cargo","check"])]
    rust_asset_pack: bool,

    /// Emit a separate FILE.meshes.json for --emit rust-meshes.
    #[arg(long, requires = "rust_asset_pack")]
    split_meshes: bool,

    /// Generate only this exported entry and its component dependencies.
    #[arg(long, value_name="NAME", conflicts_with_all=["check","cargo"])]
    rust_component: Option<String>,

    /// Source and resource tree to package with --emit runtime-bundle. Defaults to the entry directory.
    #[arg(long, value_name = "DIRECTORY")]
    bundle_root: Option<PathBuf>,

    /// Include typed host sources in a runtime bundle.
    #[arg(long, value_enum)]
    mobile_bindings: Option<MobileLanguage>,

    /// Package for generated Kotlin sources.
    #[arg(long)]
    kotlin_package: Option<String>,

    /// Generate Rust and print Cargo rebuild directives for sources and assets.
    #[arg(long, requires = "output", conflicts_with_all = ["emit", "check"])]
    cargo: bool,

    /// Generate a hot-reloadable component API for a Cargo development build.
    #[arg(long, requires = "cargo")]
    live_reload: bool,

    /// Resolve runtime symbols through the alias supplied by xrack::include_modules!().
    #[arg(long, requires = "cargo")]
    cargo_facade: bool,

    /// Resolve resources only from the declared assets.
    #[arg(long)]
    restrict_assets: bool,

    /// Declare a resource file. May be supplied multiple times.
    #[arg(long = "asset", value_name = "FILE")]
    assets: Vec<PathBuf>,

    /// Resolve imports only from the declared sources.
    #[arg(long)]
    restrict_sources: bool,

    /// Declare an imported .xr file. May be supplied multiple times.
    #[arg(long = "source", value_name = "FILE")]
    sources: Vec<PathBuf>,

    /// Component declaring the test in a .xr test file with several definitions.
    #[arg(long)]
    test_definition: Option<String>,
}

fn run(args: Args) -> Result<(), CompilerError> {
    if args.rust_component.is_some() && !matches!(args.emit, Emit::Rust) {
        return Err(CompilerError::Resources(
            "--rust-component requires --emit rust".into(),
        ));
    }
    if matches!(args.emit, Emit::RustMeshes) && (args.check || args.output.is_none()) {
        return Err(CompilerError::Resources(
            "--emit rust-meshes requires --output".into(),
        ));
    }
    if args.rust_asset_pack && !matches!(args.emit, Emit::Rust) {
        return Err(CompilerError::Resources(
            "--rust-asset-pack requires --emit rust".into(),
        ));
    }
    if matches!(args.emit, Emit::StageRoute) {
        let path = PathBuf::from(&args.input);
        let json = fs::read(&path).map_err(|source| CompilerError::Io { path, source })?;
        let route: xrack_syntax::stage_route::StageRoute = serde_json::from_slice(&json)?;
        let result = route.check();
        return if args.check {
            match result {
                xrack_syntax::stage_route::StageRouteResult::Reachable => Ok(()),
                xrack_syntax::stage_route::StageRouteResult::Unreachable => {
                    Err(CompilerError::Resources(
                        "The objective is unreachable with the authored switches and portals."
                            .into(),
                    ))
                }
                xrack_syntax::stage_route::StageRouteResult::Limit => {
                    Err(CompilerError::Resources(
                        "The stage route checker reached its search budget.".into(),
                    ))
                }
                xrack_syntax::stage_route::StageRouteResult::Invalid => Err(
                    CompilerError::Resources("Invalid stage route geometry.".into()),
                ),
            }
        } else {
            write_output(args.output, serde_json::to_string(&result)?)
        };
    }
    if matches!(args.emit, Emit::TiledXml) {
        let json = xrack_resources::normalize_tiled_xml(std::path::Path::new(&args.input))
            .map_err(CompilerError::Resources)?;
        return if args.check {
            Ok(())
        } else {
            write_output(args.output, json)
        };
    }
    if matches!(args.emit, Emit::TileAtlas) {
        let png = xrack_resources::pack_tile_atlas(std::path::Path::new(&args.input))
            .map_err(CompilerError::Resources)?;
        if args.check {
            return Ok(());
        }
        let path = args.output.ok_or_else(|| {
            CompilerError::Resources("--emit tile-atlas requires an output PNG file (-o)".into())
        })?;
        return fs::write(&path, png).map_err(|source| CompilerError::Io { path, source });
    }
    if args.bundle_root.is_some() && !matches!(args.emit, Emit::RuntimeBundle) {
        return Err(CompilerError::Resources(
            "--bundle-root requires --emit runtime-bundle".into(),
        ));
    }
    if args.mobile_bindings.is_some() && !matches!(args.emit, Emit::RuntimeBundle) {
        return Err(CompilerError::Resources(
            "--mobile-bindings requires --emit runtime-bundle".into(),
        ));
    }
    if args.kotlin_package.is_some()
        && !(matches!(args.emit, Emit::Kotlin)
            || matches!(args.mobile_bindings, Some(MobileLanguage::Kotlin)))
    {
        return Err(CompilerError::Resources(
            "--kotlin-package requires Kotlin output".into(),
        ));
    }
    if matches!(args.emit, Emit::UiTest | Emit::UiTestRust) {
        if args.check {
            return Err(CompilerError::UiTest(
                "--check does not run UI tests".into(),
            ));
        }
        return ui_test_cli::run(
            std::path::Path::new(&args.input),
            matches!(args.emit, Emit::UiTestRust),
            args.test_definition.as_deref(),
            args.output,
        );
    }
    if args.test_definition.is_some() {
        return Err(CompilerError::UiTest(
            "--test-definition requires UI test mode".into(),
        ));
    }
    if matches!(args.emit, Emit::LightmapsFromSamples) {
        if args.check
            || args.restrict_assets
            || args.restrict_sources
            || !args.assets.is_empty()
            || !args.sources.is_empty()
        {
            return Err(CompilerError::Resources(
                "lightmap sample replay takes a sample file and postprocessing settings".into(),
            ));
        }
        let output = args.output.as_deref().ok_or_else(|| {
            CompilerError::Resources(
                "--emit lightmaps-from-samples requires --output DIRECTORY".into(),
            )
        })?;
        return bake_cli::replay(std::path::Path::new(&args.input), &args.bake, output);
    }
    if matches!(args.emit, Emit::Preview | Emit::LiveModule) && !args.check {
        let input: serde_json::Value = serde_json::from_reader(io::stdin().lock())?;
        let text = input["text"].as_str().ok_or_else(|| CompilerError::Io {
            path: args.input.clone().into(),
            source: io::Error::new(io::ErrorKind::InvalidData, "preview requires a text buffer"),
        })?;
        let buffers = input
            .get("buffers")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        if matches!(args.emit, Emit::LiveModule) {
            let module = xrack_compiler::prepare_preview(text, &args.input, buffers)?;
            return write_output(
                args.output,
                serde_json::to_string(&serde_json::json!({
                    "mlir": module.module.to_mlir(),
                    "inputs": module.inputs,
                }))?,
            );
        }
        let preview = xrack_compiler::compile_preview(text, &args.input, buffers)?;
        return write_output(
            args.output,
            serde_json::to_string(&serde_json::json!({
                "protocol": 2,
                "rust": rust_source(preview.rust),
                "components": preview.components,
                "inputs": preview.inputs,
                "version": env!("CARGO_PKG_VERSION"),
            }))?,
        );
    }
    let source = fs::read_to_string(&args.input).map_err(|source| CompilerError::Io {
        path: (&args.input).into(),
        source,
    })?;
    let diagnostic = |diagnostics| CompilerError::Diagnostics {
        filename: args.input.clone(),
        diagnostics,
    };
    let assets =
        (args.restrict_assets || !args.assets.is_empty()).then_some(args.assets.as_slice());
    if matches!(args.emit, Emit::RustMeshes) {
        let (path, name) = pack_file(&args)?;
        let (tokens, bytes) = xrack_compiler::generate_mesh_library(&source, &args.assets, &name)?;
        write_bytes(path, bytes)?;
        return write_output(args.output, rust_source(tokens));
    }
    let sources =
        (args.restrict_sources || !args.sources.is_empty()).then_some(args.sources.as_slice());
    if matches!(args.emit, Emit::Package) && !args.check {
        let output = args.output.as_deref().ok_or_else(|| {
            CompilerError::Resources("--emit package requires --output DIRECTORY".into())
        })?;
        xrack_compiler::pack_module(std::path::Path::new(&args.input), output, sources, assets)?;
        return Ok(());
    }
    if matches!(args.emit, Emit::RuntimeBundle) && !args.check {
        let output = args.output.as_deref().ok_or_else(|| {
            CompilerError::Resources("--emit runtime-bundle requires --output DIRECTORY".into())
        })?;
        let bindings = args
            .mobile_bindings
            .map(|language| language.bindings(args.kotlin_package.as_deref()));
        xrack_compiler::pack_runtime_bundle_with_bindings(
            std::path::Path::new(&args.input),
            args.bundle_root.as_deref(),
            output,
            sources,
            assets,
            bindings.as_ref(),
        )?;
        return Ok(());
    }
    if matches!(args.emit, Emit::Lightmaps) && !args.check {
        let output = args.output.as_deref().ok_or_else(|| {
            CompilerError::Resources("--emit lightmaps requires --output DIRECTORY".into())
        })?;
        let document = parse_document(&source, &args.input, sources)?;
        let (module, translations) =
            xrack_compiler::prepare_runtime_module(&document, &args.input, assets)?;
        let (program, _) = xrack_interpreter::Program::from_module_with_declared_resources(
            &module,
            &args.input,
            translations,
            assets,
        )
        .map_err(|error| CompilerError::Resources(error.to_string()))?;
        return bake_cli::run(&program, &args.bake, output);
    }
    if args.cargo {
        let (rust, inputs, warnings) =
            compile_cargo_with_warnings(&source, &args.input, sources, assets, args.live_reload)?;
        let directives = inputs
            .iter()
            .map(|path| {
                path.to_str()
                    .filter(|path| !path.contains(['\r', '\n']))
                    .ok_or_else(|| CompilerError::Io {
                        path: path.clone(),
                        source: io::Error::new(io::ErrorKind::InvalidInput, "invalid Cargo path"),
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let rust = if args.cargo_facade {
            use_facade_runtime(rust)
        } else {
            rust
        };
        write_output(args.output, rust_source(rust))?;
        for warning in warnings {
            println!("cargo::warning={}", warning.replace(['\r', '\n'], " "));
        }
        for path in directives {
            println!("cargo::rerun-if-changed={path}");
        }
        return Ok(());
    }
    let mut doc = if matches!(args.emit, Emit::Ast) && !args.check {
        parse(&source).map_err(diagnostic)?
    } else {
        parse_document(&source, &args.input, sources)?
    };
    if let Some(component) = &args.rust_component {
        xrack_compiler::select_component(&mut doc, component)?;
    }
    let text = match args.emit {
        _ if args.check => {
            check_document(&doc, &args.input, assets)?;
            for warning in anchor_warning_messages(&doc, &args.input) {
                eprintln!("warning: {warning}");
            }
            return Ok(());
        }
        Emit::Ast => serde_json::to_string_pretty(&doc)?,
        Emit::Hir => serde_json::to_string_pretty(&semantic::analyze(&doc).map_err(diagnostic)?)?,
        Emit::UpdatePlan => {
            serde_json::to_string_pretty(&xrack_compiler::lower(&doc, &args.input)?.update_plan())?
        }
        Emit::MlirRaw => mlir::lower(&doc, &args.input).map_err(diagnostic)?,
        Emit::Mlir => match args.output.as_deref() {
            Some(output) => export_mlir_to(&doc, &args.input, assets, output)?,
            None => export_mlir(&doc, &args.input, assets)?,
        },
        Emit::RustMeshes
        | Emit::Preview
        | Emit::LiveModule
        | Emit::Package
        | Emit::RuntimeBundle
        | Emit::Lightmaps
        | Emit::LightmapsFromSamples
        | Emit::TileAtlas
        | Emit::TiledXml
        | Emit::StageRoute
        | Emit::UiTest
        | Emit::UiTestRust => {
            unreachable!("handled before emitting text")
        }
        Emit::Rust if args.rust_asset_pack => {
            let (path, name) = pack_file(&args)?;
            let (tokens, bytes) = if args.split_meshes {
                let (tokens, bytes, plan) =
                    xrack_compiler::generate_split_document(&doc, &args.input, assets, &name)?;
                write_bytes(path.with_extension("meshes.json"), plan)?;
                (tokens, bytes)
            } else {
                xrack_compiler::generate_document_with_asset_pack(&doc, &args.input, assets, &name)?
            };
            write_bytes(path, bytes)?;
            rust_source(tokens)
        }
        Emit::Rust => rust_source(generate_document(&doc, &args.input, assets)?),
        Emit::Interface | Emit::Swift | Emit::Kotlin => {
            let (module, _) = xrack_compiler::prepare_runtime_module(&doc, &args.input, assets)?;
            let schema =
                xrack_compiler::host_interface(&module).map_err(CompilerError::Resources)?;
            match args.emit {
                Emit::Swift | Emit::Kotlin => {
                    let language = if matches!(args.emit, Emit::Swift) {
                        MobileLanguage::Swift
                    } else {
                        MobileLanguage::Kotlin
                    };
                    let bindings = language.bindings(args.kotlin_package.as_deref());
                    xrack_compiler::generate_mobile_bindings(&schema, &bindings)
                        .map_err(CompilerError::Resources)?
                }
                _ => serde_json::to_string_pretty(&schema)?,
            }
        }
        Emit::RustLive => rust_source(generate_live_document(&doc, &args.input, assets)?),
    };
    if !matches!(args.emit, Emit::Ast) {
        for warning in anchor_warning_messages(&doc, &args.input) {
            eprintln!("warning: {warning}");
        }
    }
    write_output(args.output, text)
}

fn use_facade_runtime(tokens: TokenStream) -> TokenStream {
    let mut tokens = tokens.into_iter().peekable();
    let mut result = TokenStream::new();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Group(group) => {
                let mut rewritten =
                    Group::new(group.delimiter(), use_facade_runtime(group.stream()));
                rewritten.set_span(group.span());
                result.extend([TokenTree::Group(rewritten)]);
            }
            TokenTree::Punct(first)
                if first.as_char() == ':' && first.spacing() == Spacing::Joint =>
            {
                let second = tokens.next_if(|next| {
                    matches!(next, TokenTree::Punct(punctuation) if punctuation.as_char() == ':')
                });
                if let Some(second) = second {
                    if let Some(TokenTree::Ident(runtime)) = tokens.next_if(
                        |next| matches!(next, TokenTree::Ident(name) if name == "xrack_runtime" || name == "xrack_preview"),
                    ) {
                        result.extend([TokenTree::Ident(Ident::new(
                            if runtime == "xrack_runtime" { "__xrack_runtime" } else { "__xrack_live" },
                            runtime.span(),
                        ))]);
                    } else {
                        result.extend([TokenTree::Punct(first), second]);
                    }
                } else {
                    result.extend([TokenTree::Punct(first)]);
                }
            }
            other => result.extend([other]),
        }
    }
    result
}

fn rust_source(tokens: impl std::fmt::Display) -> String {
    format!("// Generated by xrackc. Edit the .xr source file.\n{tokens}\n")
}

fn pack_file(args: &Args) -> Result<(PathBuf, String), CompilerError> {
    let path = args
        .output
        .as_deref()
        .ok_or_else(|| {
            CompilerError::Resources("resource pack requires a Rust output file".into())
        })?
        .with_added_extension("bin");
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| CompilerError::Resources("invalid Rust asset pack file name".into()))?
        .to_owned();
    Ok((path, name))
}

fn write_bytes(path: PathBuf, bytes: Vec<u8>) -> Result<(), CompilerError> {
    fs::write(&path, bytes).map_err(|source| CompilerError::Io { path, source })
}

fn write_output(output: Option<PathBuf>, text: String) -> Result<(), CompilerError> {
    if let Some(path) = output {
        fs::write(&path, text).map_err(|source| CompilerError::Io { path, source })?;
    } else {
        println!("{text}");
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
