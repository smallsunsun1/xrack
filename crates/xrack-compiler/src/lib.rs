//! Compiler orchestration: ANTLR4 → AST → XR dialect → Rust.
use proc_macro2::TokenStream;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub mod aot;
mod error;
mod incremental;
mod mobile_bindings;
mod modules;
mod package;
mod runtime_bundle;
pub mod widgets;
pub use error::CompilerError;
pub use mobile_bindings::{MobileBindings, generate_mobile_bindings};
pub use modules::{parse_document, select_component, select_components};
pub use package::pack_module;
pub use runtime_bundle::{pack_runtime_bundle, pack_runtime_bundle_with_bindings};

pub use xrack_codegen as codegen;
pub use xrack_ir as ir;
pub use xrack_ir::semantic;
pub use xrack_mlir as mlir;
pub use xrack_mlir::host_interface;
pub use xrack_parser::{ast, parse};
use xrack_resources::{
    PrepareMlirError, PreparedSourceResources, embed_text_assets, prepare_mlir, prepare_module,
    resolve_assets, resolve_translations,
};

fn prepare_error(error: PrepareMlirError) -> CompilerError {
    match error {
        PrepareMlirError::Mlir(message) => CompilerError::Mlir(message),
        PrepareMlirError::Resources(message) => CompilerError::Resources(message),
    }
}

pub struct Compilation {
    pub rust: TokenStream,
    pub mlir: String,
}

pub fn compile(source: &str, filename: &str) -> Result<Compilation, CompilerError> {
    let doc = parse_document(source, filename, None)?;
    let (processed, translations) = prepare(&doc, filename, None, &BTreeMap::new())?;
    let mut inputs = BTreeSet::new();
    Ok(Compilation {
        rust: emit_with_inputs(&processed, filename, None, translations, &mut inputs)?,
        mlir: processed.to_mlir(),
    })
}

pub struct Preview {
    pub rust: TokenStream,
    pub components: Vec<String>,
    pub inputs: BTreeSet<PathBuf>,
}

pub struct PreviewModule {
    pub module: mlir::Module,
    pub components: Vec<String>,
    pub inputs: BTreeSet<PathBuf>,
    translations: PreparedSourceResources,
}

pub struct PreviewAssets {
    pub fonts: Vec<Vec<u8>>,
    pub images: BTreeMap<String, codegen::EmbeddedImage>,
    pub inputs: BTreeSet<PathBuf>,
}

pub fn load_preview_assets(
    module: &mlir::Module,
    filename: &str,
) -> Result<PreviewAssets, CompilerError> {
    module.verify().map_err(CompilerError::Mlir)?;
    let assets =
        resolve_assets(module, Path::new(filename), None).map_err(CompilerError::Resources)?;
    codegen::check_nine_slices(module, &assets.images).map_err(CompilerError::Resources)?;
    Ok(PreviewAssets {
        fonts: assets.fonts,
        images: assets.images,
        inputs: assets.inputs,
    })
}

impl PreviewModule {
    pub fn take_translation_catalog(&mut self) -> Option<codegen::EmbeddedTranslations> {
        self.translations.catalog.take()
    }
}

/// Prepare the editor buffer and its open imports for either preview backend.
pub fn prepare_preview(
    source: &str,
    filename: &str,
    buffers: BTreeMap<PathBuf, String>,
) -> Result<PreviewModule, CompilerError> {
    prepare_preview_with_ui_modules(source, filename, buffers, None)
}

/// Prepare an embedded compiler's source with a host-provided `xrack/ui` directory.
pub fn prepare_preview_with_ui_modules(
    source: &str,
    filename: &str,
    buffers: BTreeMap<PathBuf, String>,
    ui_modules: Option<&Path>,
) -> Result<PreviewModule, CompilerError> {
    PreviewCompiler::single_use().prepare_with_ui_modules(source, filename, buffers, ui_modules)
}

/// Frontend snapshots and verified bytecode can move to the watcher thread.
/// Raw operations are private to the active session on the compiling thread.
pub struct CompilerSession<Backend = ()> {
    frontend: ir::FrontendSession,
    optimized: Option<mlir::OptimizationCache>,
    stages: incremental::Stages,
    backend: Backend,
}

impl<Backend: Default> Default for CompilerSession<Backend> {
    fn default() -> Self {
        Self {
            frontend: ir::FrontendSession::default(),
            optimized: Some(mlir::OptimizationCache::default()),
            stages: incremental::Stages::default(),
            backend: Backend::default(),
        }
    }
}

impl<Backend: Default> CompilerSession<Backend> {
    /// Single-use jobs skip all persistent frontend and backend snapshots.
    pub fn single_use() -> Self {
        Self {
            frontend: ir::FrontendSession::single_use(),
            optimized: None,
            stages: incremental::Stages::default(),
            backend: Backend::default(),
        }
    }
}

impl<Backend> CompilerSession<Backend> {
    pub fn frontend(&self) -> &ir::FrontendSession {
        &self.frontend
    }

    pub fn reused_lowering(&self) -> &BTreeSet<String> {
        &self.stages.lowered
    }

    pub fn reused_component_passes(&self) -> &BTreeSet<String> {
        &self.stages.passes
    }

    pub fn reused_optimization(&self) -> bool {
        self.optimized
            .as_ref()
            .is_some_and(mlir::OptimizationCache::hit)
    }
}

fn prepare_resolved(
    raw: mlir::Module,
    entry: &Path,
    declared_assets: Option<&[PathBuf]>,
    buffers: &BTreeMap<PathBuf, String>,
    optimized: Option<&mut mlir::OptimizationCache>,
    stages: &mut incremental::Stages,
) -> Result<(mlir::Module, PreparedSourceResources), CompilerError> {
    // Translation catalogs and text assets are refreshed before considering
    // a hit. Identical syntax does not imply identical resource contents.
    xrack_resources::prepare_module_with(raw, entry, declared_assets, buffers, |module| {
        match optimized {
            Some(cache) => stages.optimize(cache, module),
            None => module.optimize(),
        }
    })
    .map_err(prepare_error)
}

pub type PreviewCompiler = CompilerSession<()>;

impl PreviewCompiler {
    pub fn prepare(
        &mut self,
        source: &str,
        filename: &str,
        buffers: BTreeMap<PathBuf, String>,
    ) -> Result<PreviewModule, CompilerError> {
        self.prepare_with_ui_modules(source, filename, buffers, None)
    }

    pub fn prepare_with_ui_modules(
        &mut self,
        source: &str,
        filename: &str,
        buffers: BTreeMap<PathBuf, String>,
        ui_modules: Option<&Path>,
    ) -> Result<PreviewModule, CompilerError> {
        self.stages.begin(self.optimized.as_mut());
        let modules::PreviewSources {
            document: doc,
            mut inputs,
            buffers,
        } = modules::PreviewSources::resolve(
            &mut self.frontend,
            source,
            filename,
            buffers,
            ui_modules,
        )?;
        let mut components: Vec<_> = doc
            .components
            .iter()
            .filter(|component| {
                !component.global
                    && component.base != "Object"
                    && component
                        .filename
                        .as_deref()
                        .is_none_or(|path| path == filename)
            })
            .collect();
        // Default to an exported entry component, retaining source order among peers.
        components.sort_by_key(|component| !component.exported);
        let components = components
            .iter()
            .map(|component| component.name.clone())
            .collect();
        let checked = self
            .frontend
            .analyze(&doc)
            .map_err(|diagnostics| frontend_error(filename, diagnostics))?;
        let raw = self.stages.lower(&checked, filename)?;
        let (module, translations) = prepare_resolved(
            raw,
            Path::new(filename),
            None,
            &buffers,
            self.optimized.as_mut(),
            &mut self.stages,
        )?;
        inputs.insert(filename.into());
        inputs.extend(translations.inputs.iter().cloned());
        Ok(PreviewModule {
            module,
            components,
            inputs,
            translations,
        })
    }
}

fn frontend_error(filename: &str, diagnostics: Vec<ast::Diagnostic>) -> CompilerError {
    CompilerError::Diagnostics {
        filename: filename.into(),
        diagnostics,
    }
}

/// Prepare standalone XR dialect IR and resolve assets relative to its file.
pub fn prepare_mlir_preview(source: &str, filename: &str) -> Result<PreviewModule, CompilerError> {
    let (module, translations) =
        prepare_mlir(source, Path::new(filename)).map_err(prepare_error)?;
    let components = module
        .operations()
        .filter(|op| {
            op.name() == "xr.component"
                && op.attribute("exported") == Some("true")
                && op.attribute("global") != Some("true")
                && op.attribute("xr.object") != Some("true")
        })
        .filter_map(|op| op.attribute("sym_name").map(str::to_owned))
        .collect();
    let mut inputs = BTreeSet::from([filename.into()]);
    inputs.extend(translations.inputs.iter().cloned());
    Ok(PreviewModule {
        module,
        components,
        inputs,
        translations,
    })
}

/// Generate a snapshot host interface for the editor buffer and its open imports.
pub fn compile_preview(
    source: &str,
    filename: &str,
    buffers: BTreeMap<PathBuf, String>,
) -> Result<Preview, CompilerError> {
    let PreviewModule {
        module,
        components,
        mut inputs,
        translations,
    } = prepare_preview(source, filename, buffers)?;
    let mut rust = emit_with_inputs(&module, filename, None, translations, &mut inputs)?;
    rust.extend(codegen::preview_factory(
        components.iter().map(String::as_str),
    ));
    Ok(Preview {
        rust,
        components,
        inputs,
    })
}

pub fn generate_rust(
    module: &mlir::Module,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
) -> Result<TokenStream, CompilerError> {
    module.verify().map_err(CompilerError::Mlir)?;
    let translations = resolve_translations(
        module,
        Path::new(filename),
        declared_assets,
        &BTreeMap::new(),
    )
    .map_err(CompilerError::Resources)?;
    emit_with_inputs(
        module,
        filename,
        declared_assets,
        PreparedSourceResources {
            catalog: translations.catalog,
            inputs: translations.inputs,
        },
        &mut BTreeSet::new(),
    )
}

pub fn generate_document(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
) -> Result<TokenStream, CompilerError> {
    let (module, translations) = prepare(document, filename, declared_assets, &BTreeMap::new())?;
    emit_with_inputs(
        &module,
        filename,
        declared_assets,
        translations,
        &mut BTreeSet::new(),
    )
}

/// Produce a normal AOT module and its compile-time binary resource input.
#[doc(hidden)]
pub fn generate_document_with_asset_pack(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    pack_name: &str,
) -> Result<(TokenStream, Vec<u8>), CompilerError> {
    let (module, translations) = prepare(document, filename, declared_assets, &BTreeMap::new())?;
    let assets = resolve_assets(&module, Path::new(filename), declared_assets)
        .map_err(CompilerError::Resources)?;
    codegen::generate_with_asset_pack(
        &module,
        &assets,
        translations.catalog.as_ref(),
        filename,
        pack_name,
    )
    .map_err(CompilerError::Codegen)
}

/// Native runtime data are installed beside the player. The generated
/// library refers only to a relative runfile and the logical asset schema.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct NativeOutput<'a> {
    pub file: &'a Path,
    pub runfile: Option<&'a str>,
    pub split: bool,
    pub shards: bool,
    pub files: &'a [String],
    pub runtime_values: bool,
}

impl<'a> NativeOutput<'a> {
    fn write(
        self,
        assets: &xrack_resources::ResolvedAssets,
        translations: Option<&xrack_resources::EmbeddedTranslations>,
    ) -> Result<codegen::units::NativePack<'a>, CompilerError> {
        let name = self
            .file
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|name| name.ends_with(".xra"))
            .ok_or_else(|| CompilerError::Resources("expected a native .xra output".into()))?;
        let interface = xrack_resources::native::write_pack(
            self.file,
            assets,
            translations,
            self.shards,
            self.runtime_values,
        )
        .map_err(|source| CompilerError::Io {
            path: self.file.to_owned(),
            source,
        })?;
        Ok(codegen::units::NativePack {
            name,
            runfile: self.runfile.unwrap_or(name),
            interface,
            runtime_values: self.runtime_values,
        })
    }
}
fn resolve_native(
    module: &mlir::Module,
    filename: &Path,
    declared: Option<&[PathBuf]>,
    target: Option<NativeOutput<'_>>,
) -> Result<xrack_resources::ResolvedAssets, CompilerError> {
    if let Some(config) = target
        && (config.split || !config.files.is_empty())
    {
        xrack_resources::resolve_with_native_plan(
            module,
            filename,
            declared,
            config.split,
            config.files,
        )
    } else {
        xrack_resources::resolve_assets(module, filename, declared)
    }
    .map_err(CompilerError::Resources)
}

/// Emit a small Rust view and a separately installed, lazy resource pack.
/// A split mesh plan contains logical requests only. Unchanged plans do not
/// invalidate the independent geometry imports.
#[doc(hidden)]
pub fn generate_native_document(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    output: &Path,
    runfile: Option<&str>,
    split: bool,
    shards: bool,
) -> Result<(TokenStream, Option<Vec<u8>>), CompilerError> {
    generate_to_native_pack(
        document,
        filename,
        declared_assets,
        NativeOutput {
            file: output,
            runfile,
            split,
            shards,
            files: &[],
            runtime_values: false,
        },
    )
}

#[doc(hidden)]
pub fn generate_to_native_pack(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    target: NativeOutput<'_>,
) -> Result<(TokenStream, Option<Vec<u8>>), CompilerError> {
    let (module, translations) = prepare(document, filename, declared_assets, &BTreeMap::new())?;
    if target.runtime_values {
        return Err(CompilerError::Resources(
            "Runtime values require modular AOT".into(),
        ));
    }
    emit_native(
        &module,
        filename,
        declared_assets,
        translations,
        target,
        None,
    )
}

fn emit_native(
    module: &mlir::Module,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    translations: PreparedSourceResources,
    target: NativeOutput<'_>,
    inputs: Option<&mut BTreeSet<PathBuf>>,
) -> Result<(TokenStream, Option<Vec<u8>>), CompilerError> {
    let assets = resolve_native(module, Path::new(filename), declared_assets, Some(target))?;
    let pack = target.write(&assets, translations.catalog.as_ref())?;
    let rust = codegen::generate_with_external_assets(
        module,
        &assets,
        translations.catalog.as_ref(),
        filename,
        pack.name,
        pack.runfile,
        pack.interface,
    )
    .map_err(CompilerError::Codegen)?;
    let plan = assets
        .mesh_plan
        .as_ref()
        .map(serde_json::to_vec)
        .transpose()?;
    if let Some(inputs) = inputs {
        inputs.insert(filename.into());
        inputs.extend(assets.inputs);
        inputs.extend(translations.inputs);
    }
    Ok((rust, plan))
}

#[doc(hidden)]
pub fn generate_native_meshes(
    json: &str,
    assets: &[PathBuf],
    output: &Path,
    single: bool,
) -> Result<(), CompilerError> {
    let plan = serde_json::from_str(json)?;
    xrack_resources::native::write_mesh_pack(plan, assets, output, single).map_err(|source| {
        CompilerError::Io {
            path: output.to_owned(),
            source,
        }
    })
}

/// Split mesh imports out of the UI action. The serialized request list is
/// independent of view code and can be used as a Bazel action input.
#[doc(hidden)]
pub fn generate_split_document(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    pack_name: &str,
) -> Result<(TokenStream, Vec<u8>, Vec<u8>), CompilerError> {
    let (module, translations) = prepare(document, filename, declared_assets, &BTreeMap::new())?;
    let assets =
        xrack_resources::resolve_with_mesh_plan(&module, Path::new(filename), declared_assets)
            .map_err(CompilerError::Resources)?;
    let (rust, bytes) = codegen::generate_with_asset_pack(
        &module,
        &assets,
        translations.catalog.as_ref(),
        filename,
        pack_name,
    )
    .map_err(CompilerError::Codegen)?;
    let manifest = serde_json::to_vec(&assets.mesh_plan)?;
    Ok((rust, bytes, manifest))
}

#[doc(hidden)]
pub fn generate_mesh_library(
    json: &str,
    declared_assets: &[PathBuf],
    pack_name: &str,
) -> Result<(TokenStream, Vec<u8>), CompilerError> {
    let plan: xrack_resources::MeshPlan = serde_json::from_str(json)?;
    let meshes = plan
        .import(declared_assets)
        .map_err(CompilerError::Resources)?;
    codegen::generate_mesh_library(&meshes, pack_name).map_err(CompilerError::Codegen)
}

/// Compile a UI for a Cargo build script and report all source and asset files read.
pub fn compile_with_inputs(
    source: &str,
    filename: &str,
    declared_sources: Option<&[PathBuf]>,
    declared_assets: Option<&[PathBuf]>,
) -> Result<(TokenStream, BTreeSet<PathBuf>), CompilerError> {
    let (rust, inputs, _) = compile_inputs(
        source,
        filename,
        declared_sources,
        declared_assets,
        CargoOutput::Embedded,
        &[],
    )?;
    Ok((rust, inputs))
}

pub fn compile_live_with_inputs(
    source: &str,
    filename: &str,
    declared_sources: Option<&[PathBuf]>,
    declared_assets: Option<&[PathBuf]>,
) -> Result<(TokenStream, BTreeSet<PathBuf>), CompilerError> {
    let (rust, inputs, _) = compile_inputs(
        source,
        filename,
        declared_sources,
        declared_assets,
        CargoOutput::Live,
        &[],
    )?;
    Ok((rust, inputs))
}

#[doc(hidden)]
pub fn compile_cargo_with_warnings(
    source: &str,
    filename: &str,
    declared_sources: Option<&[PathBuf]>,
    declared_assets: Option<&[PathBuf]>,
    live: bool,
    roots: &[String],
) -> Result<(TokenStream, BTreeSet<PathBuf>, Vec<String>), CompilerError> {
    let output = if live {
        CargoOutput::Live
    } else {
        CargoOutput::Embedded
    };
    compile_cargo(
        source,
        filename,
        declared_sources,
        declared_assets,
        output,
        roots,
    )
}

#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum CargoOutput<'a> {
    Embedded,
    Live,
    External(&'a Path),
}

#[doc(hidden)]
pub fn compile_cargo(
    source: &str,
    filename: &str,
    declared_sources: Option<&[PathBuf]>,
    declared_assets: Option<&[PathBuf]>,
    output: CargoOutput<'_>,
    roots: &[String],
) -> Result<(TokenStream, BTreeSet<PathBuf>, Vec<String>), CompilerError> {
    let (rust, inputs, document) = compile_inputs(
        source,
        filename,
        declared_sources,
        declared_assets,
        output,
        roots,
    )?;
    Ok((rust, inputs, anchor_warning_messages(&document, filename)))
}

fn compile_inputs(
    source: &str,
    filename: &str,
    declared_sources: Option<&[PathBuf]>,
    declared_assets: Option<&[PathBuf]>,
    output: CargoOutput<'_>,
    roots: &[String],
) -> Result<(TokenStream, BTreeSet<PathBuf>, ast::Document), CompilerError> {
    let (mut document, mut inputs) =
        modules::parse_document_with_inputs(source, filename, declared_sources)?;
    if !roots.is_empty() {
        if matches!(output, CargoOutput::Live) {
            return Err(CompilerError::Resources(
                "component selection requires AOT generation".into(),
            ));
        }
        select_components(&mut document, roots)?;
    }
    let (module, translations) = prepare(&document, filename, declared_assets, &BTreeMap::new())?;
    let rust = match output {
        CargoOutput::Live => {
            inputs.extend(translations.inputs);
            inputs.extend(check_output_resources(&module, filename, declared_assets)?);
            codegen::generate_live(&module, filename, true).map_err(CompilerError::Codegen)?
        }
        CargoOutput::Embedded => emit_with_inputs(
            &module,
            filename,
            declared_assets,
            translations,
            &mut inputs,
        )?,
        CargoOutput::External(file) => {
            emit_native(
                &module,
                filename,
                declared_assets,
                translations,
                NativeOutput {
                    file,
                    runfile: None,
                    split: false,
                    shards: false,
                    files: &[],
                    runtime_values: false,
                },
                Some(&mut inputs),
            )?
            .0
        }
    };
    Ok((rust, inputs, document))
}

fn emit_with_inputs(
    module: &mlir::Module,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    translations: PreparedSourceResources,
    inputs: &mut BTreeSet<PathBuf>,
) -> Result<TokenStream, CompilerError> {
    let assets = resolve_assets(module, Path::new(filename), declared_assets)
        .map_err(CompilerError::Resources)?;
    let rust = codegen::generate_with_resolved_assets_at(
        module,
        &assets,
        translations.catalog.as_ref(),
        filename,
    )
    .map_err(CompilerError::Codegen)?;
    inputs.insert(filename.into());
    inputs.extend(assets.inputs);
    inputs.extend(translations.inputs);
    Ok(rust)
}

pub fn check_document(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
) -> Result<(), CompilerError> {
    checked_module(document, filename, declared_assets).map(|_| ())
}

/// Prepare a declared input set for offline interpreter-based tooling.
#[doc(hidden)]
pub fn prepare_runtime_module(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
) -> Result<(mlir::Module, Option<xrack_resources::EmbeddedTranslations>), CompilerError> {
    let (module, translations) = prepare(document, filename, declared_assets, &BTreeMap::new())?;
    Ok((module, translations.catalog))
}

/// Prepare the same optimized module for interpreted and generated hosts
/// that persist explicitly selected root properties across instances.
#[doc(hidden)]
pub fn prepare_host_storage(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    component: &str,
    fields: &[&str],
) -> Result<(mlir::Module, PreparedSourceResources), CompilerError> {
    let module = lower_raw(document, filename)?
        .with_host_storage(component, fields)
        .map_err(CompilerError::Mlir)?;
    prepare_module(
        module,
        Path::new(filename),
        declared_assets,
        &BTreeMap::new(),
    )
    .map_err(prepare_error)
}

#[doc(hidden)]
pub fn generate_with_host_storage(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    component: &str,
    fields: &[&str],
) -> Result<TokenStream, CompilerError> {
    let (module, translations) =
        prepare_host_storage(document, filename, declared_assets, component, fields)?;
    emit_with_inputs(
        &module,
        filename,
        declared_assets,
        translations,
        &mut BTreeSet::new(),
    )
}

/// Export optimized XR dialect text after checking the resources used at runtime.
pub fn export_mlir(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
) -> Result<String, CompilerError> {
    checked_module(document, filename, declared_assets).map(|module| module.to_mlir())
}

/// Export optimized MLIR with file resources relative to its output location.
pub fn export_mlir_to(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    output: &Path,
) -> Result<String, CompilerError> {
    fn directory(file: &Path) -> Result<PathBuf, CompilerError> {
        let parent = file
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        parent.canonicalize().map_err(|source| CompilerError::Io {
            path: parent.into(),
            source,
        })
    }

    fn relative_path(from: &Path, to: &Path) -> Option<PathBuf> {
        from.ancestors()
            .take_while(|ancestor| ancestor.has_root())
            .enumerate()
            .find_map(|(levels, ancestor)| {
                let suffix = to.strip_prefix(ancestor).ok()?;
                let mut relative: PathBuf = std::iter::repeat_n("..", levels).collect();
                relative.push(suffix);
                Some(relative)
            })
    }

    fn resource_path(path: &Path) -> Result<String, String> {
        let text = path.to_str().ok_or_else(|| {
            format!(
                "resource path {} cannot be written as UTF-8",
                path.display()
            )
        })?;
        #[cfg(windows)]
        if path.is_relative() {
            return Ok(text.replace('\\', "/"));
        }
        Ok(text.to_owned())
    }

    let module = checked_module(document, filename, declared_assets)?;
    let input_dir = directory(Path::new(filename))?;
    let output_dir = directory(output)?;
    let module = if input_dir == output_dir {
        module
    } else {
        let prefix = relative_path(&output_dir, &input_dir);
        module
            .map_file_resource_paths(|path| {
                let prefix = prefix.as_ref().ok_or_else(|| {
                    format!(
                        "cannot reference resource {path:?} from {}",
                        output.display()
                    )
                })?;
                resource_path(&prefix.join(path))
            })
            .map_err(CompilerError::Resources)?
    };
    let module = module
        .map_runtime_asset_source_files(|op| {
            let source = Path::new(xrack_resources::visual::asset_declaration_file(
                op, filename,
            ));
            let name = source.file_name().ok_or_else(|| {
                format!("media declaration {} has no file name", source.display())
            })?;
            let path = directory(source)
                .map(|parent| parent.join(name))
                .or_else(|_| {
                    std::path::absolute(source).map_err(|source_error| CompilerError::Io {
                        path: source.into(),
                        source: source_error,
                    })
                })
                .map_err(|error| error.to_string())?;
            resource_path(&relative_path(&output_dir, &path).unwrap_or(path))
        })
        .map_err(CompilerError::Resources)?;
    Ok(module.to_mlir())
}

pub fn generate_live_document(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
) -> Result<TokenStream, CompilerError> {
    let module = checked_module(document, filename, declared_assets)?;
    codegen::generate_live(&module, filename, false).map_err(CompilerError::Codegen)
}

fn checked_module(
    document: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
) -> Result<mlir::Module, CompilerError> {
    let (module, _) = prepare(document, filename, declared_assets, &BTreeMap::new())?;
    check_output_resources(&module, filename, declared_assets)?;
    Ok(module)
}

pub fn check_resources(
    module: &mlir::Module,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
) -> Result<(), CompilerError> {
    module.verify().map_err(CompilerError::Mlir)?;
    resolve_translations(
        module,
        Path::new(filename),
        declared_assets,
        &BTreeMap::new(),
    )
    .map_err(CompilerError::Resources)?;
    check_output_resources(module, filename, declared_assets).map(|_| ())
}

fn check_output_resources(
    module: &mlir::Module,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
) -> Result<BTreeSet<PathBuf>, CompilerError> {
    let assets = resolve_assets(module, Path::new(filename), declared_assets)
        .map_err(CompilerError::Resources)?;
    codegen::check_nine_slices(module, &assets.images).map_err(CompilerError::Resources)?;
    codegen::check_markdown(module).map_err(CompilerError::Codegen)?;
    Ok(assets.inputs)
}

fn prepare(
    doc: &ast::Document,
    filename: &str,
    declared_assets: Option<&[PathBuf]>,
    buffers: &BTreeMap<PathBuf, String>,
) -> Result<(mlir::Module, PreparedSourceResources), CompilerError> {
    prepare_module(
        lower_raw(doc, filename)?,
        Path::new(filename),
        declared_assets,
        buffers,
    )
    .map_err(prepare_error)
}

/// Collect pass changes with the same source and import resolution as live preview.
pub fn optimization_report_for_buffers(
    source: &str,
    filename: &str,
    buffers: BTreeMap<PathBuf, String>,
) -> Result<serde_json::Value, CompilerError> {
    let modules::PreviewSources {
        document: doc,
        buffers,
        ..
    } = modules::PreviewSources::resolve(
        &mut ir::FrontendSession::single_use(),
        source,
        filename,
        buffers,
        None,
    )?;
    optimization_report(&doc, filename, None, &buffers)
}

pub fn optimization_report(
    doc: &ast::Document,
    filename: &str,
    assets: Option<&[PathBuf]>,
    buffers: &BTreeMap<PathBuf, String>,
) -> Result<serde_json::Value, CompilerError> {
    let (module, _) = embed_text_assets(
        lower_raw(doc, filename)?,
        Path::new(filename),
        assets,
        buffers,
    )
    .map_err(CompilerError::Resources)?;
    let (_, report) = module.optimize_with_report().map_err(CompilerError::Mlir)?;
    Ok(report)
}

/// Validate the source and run the native MLIR pass pipeline.
pub fn lower(doc: &ast::Document, filename: &str) -> Result<mlir::Module, CompilerError> {
    let (module, _) = embed_text_assets(
        lower_raw(doc, filename)?,
        Path::new(filename),
        None,
        &BTreeMap::new(),
    )
    .map_err(CompilerError::Resources)?;
    module.optimize().map_err(CompilerError::Mlir)
}

fn lower_raw(doc: &ast::Document, filename: &str) -> Result<mlir::Module, CompilerError> {
    mlir::lower_module(doc, filename).map_err(|diagnostics| CompilerError::Diagnostics {
        filename: filename.into(),
        diagnostics,
    })
}

pub fn format_diagnostics(filename: &str, diagnostics: &[ast::Diagnostic]) -> String {
    diagnostics
        .iter()
        .map(|d| format!("{filename}:{d}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[doc(hidden)]
pub fn anchor_warning_messages(document: &ast::Document, filename: &str) -> Vec<String> {
    semantic::anchor_size_warnings(document)
        .into_iter()
        .map(|warning| {
            let file = warning
                .span
                .source
                .checked_sub(1)
                .and_then(|index| document.source_files.get(index))
                .map_or(filename, String::as_str);
            format!("{file}:{warning}")
        })
        .collect()
}
