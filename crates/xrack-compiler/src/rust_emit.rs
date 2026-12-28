//! Shared by the Bazel generator and the full CLI. Asset packs and their
//! manifests use the same paths, checks and component selection in both.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use xrack_compiler::CompilerError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Aot,
    Live,
    Meshes,
}
#[derive(Debug, clap::Args)]
pub(super) struct UnitOptions {
    /// Emit a root crate, shared resources and a portable .units.json manifest.
    #[arg(long, value_name = "NAME")]
    aot_crate: Option<String>,
    /// Emit typed literal data for the launcher to install before constructing UI.
    #[arg(long, requires = "aot_crate")]
    aot_values: bool,
    /// Supply this native panel through a launcher-installed typed factory.
    #[arg(long, requires = "aot_values", value_name = "UNIT")]
    aot_panel: Vec<String>,
    /// Assign non-root components to this many stable, independently linked crates.
    #[arg(long, requires = "aot_values", conflicts_with_all = ["aot_panel","aot_unit","aot_unit_budget"], value_name = "COUNT")]
    aot_panel_shards: Option<usize>,
    /// Pin a source to a crate. Repeat for every imported component module.
    #[arg(long, requires = "aot_crate", value_name = "NAME[:DEP,DEP]=SOURCE")]
    aot_unit: Vec<String>,
    /// Group adjacent modules up to this MLIR operation count. Zero keeps them separate.
    #[arg(
        long,
        requires = "aot_crate",
        conflicts_with = "aot_unit",
        value_name = "OPS"
    )]
    aot_unit_budget: Option<usize>,
}
impl UnitOptions {
    pub(super) fn enabled(&self) -> bool {
        self.aot_crate.is_some()
    }
}
#[derive(Debug, Default, clap::Args)]
pub(super) struct ExternalOptions {
    /// Write an installed .xra archive instead of linking art into Rust.
    #[arg(long, requires = "output", conflicts_with = "rust_asset_pack")]
    pub rust_external_assets: bool,
    /// Bazel runtime location of the installed .xra file.
    #[arg(long, requires = "rust_external_assets", value_name = "PATH")]
    pub asset_runfile: Option<String>,
    /// Cook each standalone GLB in its own action and .xra file.
    #[arg(long, requires = "rust_external_assets")]
    pub mesh_shards: bool,
    /// Names resolved and validated by independent asset actions.
    #[arg(
        long = "file-shard",
        requires = "rust_external_assets",
        value_name = "FILE"
    )]
    pub file_shards: Vec<String>,
    /// Emit a separate build-only import request file per standalone asset.
    #[arg(long, requires = "file_shards")]
    split_asset_plans: bool,
    /// Load typed literals from a separate data file instead of a linked value crate.
    #[arg(long,requires_all=["aot_values","rust_external_assets"])]
    aot_runtime_values: bool,
}

pub(super) struct Job<'a> {
    pub external: ExternalOptions,
    pub units: UnitOptions,
    pub mode: Mode,
    pub input: &'a str,
    pub output: Option<PathBuf>,
    pub components: &'a [String],
    pub assets: Option<&'a [PathBuf]>,
    pub sources: Option<&'a [PathBuf]>,
    pub pack: bool,
    pub split: bool,
}
/// The worker owns one generation of formatted Rust. These bytes are
/// independent of Bazel output paths, which can change between requests.
#[derive(Default)]
pub(super) struct BuildSession {
    pub compiler: xrack_compiler::aot::Session,
    formatted: BTreeMap<Vec<String>, String>,
    pub formatting_hits: usize,
}

impl Job<'_> {
    fn write_plan(&self, path: &Path, data: &[u8]) -> Result<(), CompilerError> {
        if self.external.split_asset_plans {
            let plans = xrack_resources::native::import_plans(
                serde_json::from_slice(data)?,
                &self.external.file_shards,
                self.split && !self.external.mesh_shards,
            )
            .map_err(|e| CompilerError::Resources(e.to_string()))?;
            for (file, requests) in plans {
                write_bytes(
                    path.with_added_extension(format!("import.{file}.json")),
                    &serde_json::to_vec(&requests)?,
                )?;
            }
        }
        write_bytes(path.with_added_extension("meshes.json"), data)
    }

    pub fn generate(self) -> Result<(), CompilerError> {
        let mut session = BuildSession {
            compiler: xrack_compiler::aot::Session::single_use(),
            ..Default::default()
        };
        let result = self.generate_in(&mut session);
        for warning in session.compiler.warnings() {
            eprintln!("warning: {warning}");
        }
        result
    }

    pub fn generate_in(self, session: &mut BuildSession) -> Result<(), CompilerError> {
        let external = self.external.rust_external_assets;
        if self.external.split_asset_plans && self.mode != Mode::Aot {
            return Err(CompilerError::Resources(
                "--split-asset-plans requires --emit rust".into(),
            ));
        }
        if self.split && !self.pack && !external {
            return Err(CompilerError::Resources(
                "--split-meshes requires an asset pack".into(),
            ));
        }
        if external
            && (self.mode == Mode::Live
                || (self.external.mesh_shards && !self.split && self.mode != Mode::Meshes))
        {
            return Err(CompilerError::Resources(
                "external assets require native AOT output and a mesh plan for shards".into(),
            ));
        }
        if self.mode != Mode::Aot && (!self.components.is_empty() || self.pack) {
            return Err(CompilerError::Resources(
                "component selection and resource packs require --emit rust".into(),
            ));
        }
        let source = fs::read_to_string(self.input).map_err(|source| CompilerError::Io {
            path: self.input.into(),
            source,
        })?;
        if let Some(prefix) = &self.units.aot_crate {
            if self.mode != Mode::Aot || self.components.len() != 1 || (self.split && !external) {
                return Err(CompilerError::Resources(
                    "AOT units require one root and native output for separate meshes".into(),
                ));
            }
            let path = self
                .output
                .as_deref()
                .ok_or_else(|| CompilerError::Resources("AOT units require -o FILE.rs".into()))?;
            let pack = self.pack.then(|| pack_file(Some(path))).transpose()?;
            let native = path.with_extension("xra");
            let compiled = session.compiler.compile_to(
                &source,
                self.input,
                self.sources,
                self.assets,
                &xrack_compiler::aot::Options {
                    component: &self.components[0],
                    prefix,
                    units: &self.units.aot_unit,
                    budget: self.units.aot_unit_budget.unwrap_or(1500),
                    panel_shards: self.units.aot_panel_shards,
                    pack: pack.as_ref().map(|(_, name)| name.as_str()),
                },
                self.units.aot_values,
                &self.units.aot_panel,
                external.then_some(xrack_compiler::NativeOutput {
                    file: &native,
                    runfile: self.external.asset_runfile.as_deref(),
                    split: self.split,
                    shards: self.external.mesh_shards,
                    files: &self.external.file_shards,
                    runtime_values: self.external.aot_runtime_values,
                }),
            )?;
            // The compiler has advanced. Drop previous bytes on any output
            // failure so a later request cannot mistake old data for a hit.
            let mut previous = std::mem::take(&mut session.formatted);
            session.formatting_hits = 0;
            let reuse = session.compiler.reuse();
            let files = compiled.outputs(path)?;
            if let Some(data) = &compiled.meshes {
                self.write_plan(path, data)?;
            }
            if let Some((file, bytes)) = files.values {
                write_bytes(file, &bytes)?;
            }
            if let Some((name, _)) = pack {
                write_bytes(name, &compiled.program.pack)?;
            }
            for (path, tokens) in files.rust {
                let members = files
                    .unit_files
                    .get(&path)
                    .and_then(|key| reuse.unit_members.get(key));
                // Only automatic panels have independently registered bank
                // sizes. Their imports and layout are checked by codegen.
                if let Some(members) = members {
                    let text = if members.iter().all(|s| reuse.reused.contains(s))
                        && let Some(text) = previous.remove(members)
                    {
                        session.formatting_hits += 1;
                        text
                    } else {
                        rust_source(tokens)
                    };
                    write_bytes(path, text.as_bytes())?;
                    session.formatted.insert(members.clone(), text);
                } else {
                    write_output(Some(path), rust_source(tokens))?;
                }
            }
            return write_bytes(path.with_added_extension("units.json"), &files.manifest);
        }
        if self.mode == Mode::Meshes && external {
            let path = self
                .output
                .as_deref()
                .ok_or_else(|| CompilerError::Resources("missing .xra output".into()))?;
            return xrack_compiler::generate_native_meshes(
                &source,
                self.assets.unwrap_or_default(),
                path,
                self.external.mesh_shards,
            );
        }
        if self.mode == Mode::Meshes {
            let (path, name) = pack_file(self.output.as_deref())?;
            let (tokens, bytes) = xrack_compiler::generate_mesh_library(
                &source,
                self.assets.unwrap_or_default(),
                &name,
            )?;
            write_bytes(path, &bytes)?;
            return write_output(self.output, rust_source(tokens));
        }
        let mut doc = xrack_compiler::parse_document(&source, self.input, self.sources)?;
        if !self.components.is_empty() {
            xrack_compiler::select_components(&mut doc, self.components)?;
        }
        let tokens = if self.mode == Mode::Live {
            xrack_compiler::generate_live_document(&doc, self.input, self.assets)?
        } else if external {
            let path = self.output.as_deref().ok_or_else(|| {
                CompilerError::Resources("native assets require -o FILE.rs".into())
            })?;
            let (tokens, plan) = xrack_compiler::generate_to_native_pack(
                &doc,
                self.input,
                self.assets,
                xrack_compiler::NativeOutput {
                    file: &path.with_extension("xra"),
                    runfile: self.external.asset_runfile.as_deref(),
                    split: self.split,
                    shards: self.external.mesh_shards,
                    files: &self.external.file_shards,
                    runtime_values: self.external.aot_runtime_values,
                },
            )?;
            if let Some(bytes) = plan {
                self.write_plan(path, &bytes)?;
            }
            tokens
        } else if self.pack {
            let (path, name) = pack_file(self.output.as_deref())?;
            let (tokens, bytes) = if self.split {
                let (tokens, bytes, plan) =
                    xrack_compiler::generate_split_document(&doc, self.input, self.assets, &name)?;
                write_bytes(path.with_extension("meshes.json"), &plan)?;
                (tokens, bytes)
            } else {
                xrack_compiler::generate_document_with_asset_pack(
                    &doc,
                    self.input,
                    self.assets,
                    &name,
                )?
            };
            write_bytes(path, &bytes)?;
            tokens
        } else {
            xrack_compiler::generate_document(&doc, self.input, self.assets)?
        };
        for warning in xrack_compiler::anchor_warning_messages(&doc, self.input) {
            eprintln!("warning: {warning}");
        }
        write_output(self.output, rust_source(tokens))
    }
}

pub(super) fn widgets(
    input: &str,
    names: &[String],
    output: Option<PathBuf>,
) -> Result<(), CompilerError> {
    let tokens = xrack_compiler::widgets::generate(Path::new(input), names)?;
    write_output(output, rust_source(tokens))
}

// Rust diagnostics print the source line. Keep expressions on bounded lines
// without reparsing a multi-megabyte module or modifying raw string literals.
pub(super) fn rust_source(tokens: proc_macro2::TokenStream) -> String {
    use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
    use std::fmt::Write;

    fn emit(tokens: TokenStream, out: &mut String, start: &mut usize) {
        let mut joint = false;
        let mut after_ident = false;
        for token in tokens {
            if !joint && out.len() > *start && !out.ends_with(['(', '[']) {
                if out.len() - *start >= 160 || out.ends_with([';', '{', '}']) {
                    out.push('\n');
                    *start = out.len();
                } else {
                    // Use normal Rust paths, field accesses and calls instead of
                    // inserting spaces at every token boundary. Never join a
                    // pair of independent operators or turn tuple fields into
                    // a floating-point literal.
                    let adjacent = match &token {
                        TokenTree::Ident(_) => out.ends_with("::") || out.ends_with('.'),
                        TokenTree::Punct(p) => match p.as_char() {
                            ',' | ';' => true,
                            ':' | '.' => after_ident || out.ends_with([')', ']']),
                            '!' => after_ident && p.spacing() == Spacing::Alone,
                            _ => false,
                        },
                        TokenTree::Group(g) => {
                            g.delimiter() == Delimiter::Parenthesis
                                && (after_ident || out.ends_with([')', ']', '!']))
                        }
                        TokenTree::Literal(_) => false,
                    };
                    if !adjacent {
                        out.push(' ');
                    }
                }
            }
            after_ident = matches!(&token, TokenTree::Ident(_));
            joint = matches!(&token, TokenTree::Punct(p) if p.spacing() == Spacing::Joint);
            if let TokenTree::Group(group) = token {
                let (open, close) = match group.delimiter() {
                    Delimiter::Brace => ('{', '}'),
                    Delimiter::Parenthesis => ('(', ')'),
                    Delimiter::Bracket => ('[', ']'),
                    Delimiter::None => {
                        emit(group.stream(), out, start);
                        continue;
                    }
                };
                out.push(open);
                emit(group.stream(), out, start);
                if close == '}' && !out.ends_with('{') {
                    out.push('\n');
                    *start = out.len();
                }
                out.push(close);
            } else {
                // Writing to String is infallible.
                let _ = write!(out, "{token}");
            }
        }
    }
    let mut out = String::from("// Generated by xrackc. Edit the .xr source file.\n");
    let mut start = out.len();
    emit(tokens, &mut out, &mut start);
    out.push('\n');
    out
}

fn pack_file(output: Option<&Path>) -> Result<(PathBuf, String), CompilerError> {
    let path = output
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

fn write_bytes(path: PathBuf, bytes: &[u8]) -> Result<(), CompilerError> {
    // A Cargo build script may rerun for a changed input with identical output.
    // Preserve mtime for include! users without reading devices or pipes.
    if fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
        && fs::read(&path).is_ok_and(|old| old == bytes)
    {
        return Ok(());
    }
    fs::write(&path, bytes).map_err(|source| CompilerError::Io { path, source })
}

pub(super) fn write_output(output: Option<PathBuf>, text: String) -> Result<(), CompilerError> {
    if let Some(path) = output {
        write_bytes(path, text.as_bytes())?;
    } else {
        println!("{text}");
    }
    Ok(())
}

#[test]
fn formatting_preserves_operators_paths_and_literal_contents() {
    use proc_macro2::TokenStream;
    let example = r###"
        fn invoke<'a>(x: &'a ::std::string::String) -> usize {
            let path = r#":: x :: y () ; { 1.0 }   not a token path"#;
            let tuple = ((x.len(),),);
            if tuple.0.0 >= 1 && (1..=2).contains(&1) {
                ::std::cmp::max::<usize>(x.len(), path.len())
            } else {
                0
            }
        }
        macro_rules! test { ($name:ident) => { $name!() }; }
        const _: () = assert!(1 < 2);
    "###;
    let input: TokenStream = example.parse().unwrap();
    let output = rust_source(input.clone());
    assert!(output.contains("::std::cmp::max"));
    assert!(output.contains("x.len()"));
    assert_eq!(
        input.to_string(),
        output.parse::<TokenStream>().unwrap().to_string()
    );
}

#[test]
fn asset_request_changes_stay_in_the_affected_plan() {
    use xrack_resources::{MeshPlan, native::import_plans};
    let data = serde_json::json!({
        "entry": "ui/root.xr",
        "requests": {
            "first":{"url":"a/cube.glb","automatic_lod":false,"lightmap_uv":false},
            "second":{"url":"child/../a/cube.glb","automatic_lod":true,"lightmap_uv":true},
            "other":{"url":"b/tree.glb","automatic_lod":false,"lightmap_uv":false}
        },
        "textures":{"image":"tiles/stone.png"}
    });
    let files = ["cube.glb", "tree.glb", "stone.png", "empty.png"].map(String::from);
    let split = |value| {
        import_plans(
            serde_json::from_value::<MeshPlan>(value).unwrap(),
            &files,
            false,
        )
        .unwrap()
    };
    let old = split(data.clone());
    assert_eq!(old["cube.glb"].keys().count(), 2);
    assert_eq!(old["empty.png"].keys().count(), 0);
    assert_eq!(
        serde_json::to_value(&old["cube.glb"]).unwrap()["requests"]["second"],
        data["requests"]["second"]
    );
    let mut changes = data.clone();
    changes["textures"]["added"] = "icons/empty.png".into();
    let new = split(changes);
    for key in &files {
        assert_eq!(
            serde_json::to_vec(&old[key]).unwrap() == serde_json::to_vec(&new[key]).unwrap(),
            key != "empty.png"
        );
    }
    let grouped = import_plans(
        serde_json::from_value(data.clone()).unwrap(),
        &["stone.png".into()],
        true,
    )
    .unwrap();
    assert_eq!(grouped["meshes"].keys().count(), 3);
    assert_eq!(grouped["stone.png"].keys().count(), 1);
    let parse = || serde_json::from_value(data.clone()).unwrap();
    assert!(import_plans(parse(), &files[..2], false).is_err());
    assert!(import_plans(parse(), &files[1..], false).is_err());
    for bad in [
        "../file.png",
        r"..\file.png",
        "a:bad.glb",
        "bad.txt",
        "Cube.glb",
    ] {
        let mut names = files.to_vec();
        names.push(bad.into());
        assert!(import_plans(parse(), &names, false).is_err(), "{bad}");
    }
}
