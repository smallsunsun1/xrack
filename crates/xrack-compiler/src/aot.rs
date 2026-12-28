//! AOT compilation with explicit Rust crate boundaries. Other build systems
//! can consume the same ordered plan without parsing Rust or invoking Bazel.
use super::*;
use codegen::units::{CompilationPlan, GeneratedUnits, UnitSpec};

pub struct Options<'a> {
    pub component: &'a str,
    pub prefix: &'a str,
    pub units: &'a [String],
    pub budget: usize,
    pub panel_shards: Option<usize>,
    pub pack: Option<&'a str>,
}

pub struct Compilation {
    pub program: GeneratedUnits,
    prefix: String,
    pack: Option<String>,
    native: Option<String>,
    runtime_values: bool,
    pub meshes: Option<Vec<u8>>,
}

pub struct Outputs {
    pub rust: Vec<(PathBuf, TokenStream)>,
    /// Rust files owned by individual component units. Shared data and
    /// launcher registrations are assembled separately each generation.
    pub unit_files: BTreeMap<PathBuf, String>,
    pub manifest: Vec<u8>,
    /// Optional literal data for a launcher that loads build-system runfiles.
    pub values: Option<(PathBuf, Vec<u8>)>,
}

fn declared_units(entry: &Path, specs: &[String]) -> Result<Vec<UnitSpec>, CompilerError> {
    let mut units = BTreeMap::<String, UnitSpec>::new();
    for spec in specs {
        let (left, source) = spec.split_once('=').ok_or_else(|| {
            CompilerError::Resources("Expected --aot-unit NAME[:DEP,DEP]=SOURCE".into())
        })?;
        let (name, deps) = left.split_once(':').unwrap_or((left, ""));
        let dependencies: BTreeSet<_> = deps
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let unit = units.entry(name.into()).or_insert_with(|| UnitSpec {
            name: name.into(),
            dependencies: dependencies.clone(),
            ..Default::default()
        });
        if dependencies != unit.dependencies
            || source.is_empty()
            || !unit
                .sources
                .insert(ir::modules::module_key(entry, Path::new(source)))
        {
            return Err(CompilerError::Resources(format!(
                "Duplicate source or inconsistent AOT declaration {spec}"
            )));
        }
    }
    Ok(units.into_values().collect())
}

pub fn compile(
    source: &str,
    filename: &str,
    sources: Option<&[PathBuf]>,
    assets: Option<&[PathBuf]>,
    options: &Options<'_>,
) -> Result<Compilation, CompilerError> {
    compile_with_values(source, filename, sources, assets, options, false)
}

pub fn compile_with_values(
    source: &str,
    filename: &str,
    sources: Option<&[PathBuf]>,
    assets: Option<&[PathBuf]>,
    options: &Options<'_>,
    separate_values: bool,
) -> Result<Compilation, CompilerError> {
    compile_with_panels(
        source,
        filename,
        sources,
        assets,
        options,
        separate_values,
        &[],
    )
}

/// Isolate selected units behind generated Rust interfaces. The build
/// system links the generated mounts library only at the binary boundary.
pub fn compile_with_panels(
    source: &str,
    filename: &str,
    sources: Option<&[PathBuf]>,
    assets: Option<&[PathBuf]>,
    options: &Options<'_>,
    separate_values: bool,
    panels: &[String],
) -> Result<Compilation, CompilerError> {
    let mut session = Session::single_use();
    let result = session.compile(
        source,
        filename,
        sources,
        assets,
        options,
        separate_values,
        panels,
    )?;
    for message in session.warnings() {
        eprintln!("warning: {message}");
    }
    Ok(result)
}

pub type Session = CompilerSession<Native>;

#[derive(Default)]
pub struct Native {
    warnings: Vec<String>,
    single_use: bool,
    times: BTreeMap<&'static str, u128>,
    codegen: codegen::units::ComponentCache,
    lowering: mlir::LoweringCache,
    optimized: mlir::OptimizationCache,
}

impl Session {
    /// Skip building snapshots for command-line invocations with no next request.
    pub fn single_use() -> Self {
        let mut session = Self::default();
        session.backend.single_use = true;
        session
    }

    pub fn timings_us(&self) -> &BTreeMap<&'static str, u128> {
        &self.backend.times
    }

    pub fn reused_optimization(&self) -> bool {
        self.backend.optimized.hit()
    }

    pub fn reused_lowering(&self) -> &BTreeSet<String> {
        self.backend.lowering.reused()
    }

    pub fn reuse(&self) -> &codegen::units::Reuse {
        self.backend.codegen.reuse()
    }

    pub fn warnings(&self) -> &[String] {
        &self.backend.warnings
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compile(
        &mut self,
        source: &str,
        filename: &str,
        sources: Option<&[PathBuf]>,
        assets: Option<&[PathBuf]>,
        options: &Options<'_>,
        separate_values: bool,
        panels: &[String],
    ) -> Result<Compilation, CompilerError> {
        self.compile_to(
            source,
            filename,
            sources,
            assets,
            options,
            separate_values,
            panels,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compile_to(
        &mut self,
        source: &str,
        filename: &str,
        sources: Option<&[PathBuf]>,
        assets: Option<&[PathBuf]>,
        options: &Options<'_>,
        separate_values: bool,
        panels: &[String],
        native: Option<NativeOutput<'_>>,
    ) -> Result<Compilation, CompilerError> {
        self.backend.warnings.clear();
        self.backend.times.clear();
        let mut start = std::time::Instant::now();
        let mut mark = |stage| {
            self.backend
                .times
                .insert(stage, start.elapsed().as_micros());
            start = std::time::Instant::now();
        };
        let entry = Path::new(filename);
        let specs = declared_units(entry, options.units)?;
        let mut doc = self.cache.resolve_modular(source, entry, sources)?;
        select_component(&mut doc, options.component)?;
        mark("resolve");
        let raw = if self.backend.single_use {
            lower_raw(&doc, filename)?
        } else {
            self.backend
                .lowering
                .lower(&doc, filename)
                .map_err(|diagnostics| CompilerError::Diagnostics {
                    filename: filename.into(),
                    diagnostics,
                })?
        };
        mark("lower");
        let (module, translations) =
            xrack_resources::prepare_module_with(raw, entry, assets, &BTreeMap::new(), |module| {
                if self.backend.single_use {
                    module.optimize()
                } else {
                    self.backend.optimized.optimize(module)
                }
            })
            .map_err(prepare_error)?;
        mark("optimize");
        let plan = if let Some(count) = options.panel_shards {
            if !separate_values || !panels.is_empty() || !specs.is_empty() {
                return Err(CompilerError::Resources(
                    "Automatic panel shards require separate values and no manual units".into(),
                ));
            }
            CompilationPlan::partition_panels(&module, options.component, count)
        } else {
            let plan = CompilationPlan::build(&module, &specs, options.budget)
                .map_err(CompilerError::Codegen)?;
            let plan = if separate_values {
                plan.with_separate_values()
            } else {
                plan
            };
            plan.with_panels(&module, panels)
        }
        .map_err(CompilerError::Codegen)?;
        if native.is_some() && options.pack.is_some() {
            return Err(CompilerError::Resources(
                "Select one resource output".into(),
            ));
        }
        let resources = resolve_native(&module, entry, assets, native)?;
        let pack = native
            .map(|output| output.write(&resources, translations.catalog.as_ref()))
            .transpose()?;
        let external_name = pack.as_ref().map(|v| v.name.to_owned());
        let meshes = resources
            .mesh_plan
            .as_ref()
            .map(serde_json::to_vec)
            .transpose()?;
        mark("plan_assets");
        let program = codegen::units::generate_to(
            &module,
            &resources,
            translations.catalog.as_ref(),
            entry,
            options.prefix,
            plan,
            options.pack,
            pack,
            (!self.backend.single_use).then_some(&mut self.backend.codegen),
        )
        .map_err(CompilerError::Codegen)?;
        if let Some(destination) = native.filter(|config| config.runtime_values) {
            let path = destination.file.with_extension("values.xra");
            xrack_resources::native::write_values(&path, &program.value_data())
                .map_err(|source| CompilerError::Io { path, source })?;
        }
        mark("codegen");
        self.backend.warnings = anchor_warning_messages(&doc, filename);
        Ok(Compilation {
            program,
            prefix: options.prefix.into(),
            pack: options.pack.map(str::to_owned),
            native: external_name,
            runtime_values: native.is_some_and(|output| output.runtime_values),
            meshes,
        })
    }
}
impl Compilation {
    /// Root source keeps its original filename. Paths in the manifest are
    /// relative to the output directory, including the optional asset pack.
    pub fn outputs(&self, root: &Path) -> Result<Outputs, CompilerError> {
        let stem = root
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|_| root.extension().is_some_and(|ext| ext == "rs"))
            .ok_or_else(|| {
                CompilerError::Resources(
                    "AOT output must be a Rust source path ending in .rs".into(),
                )
            })?;
        let prefix = &self.prefix;
        let shared = format!("{prefix}_shared");
        let mut rust = vec![(
            root.with_file_name(format!("{stem}_shared.rs")),
            self.program.shared.clone(),
        )];
        let mut entries = vec![
            serde_json::json!({"crate":shared,"file":format!("{stem}_shared.rs"),"dependencies":[],"pack":self.pack}),
        ];
        let mut unit_files = BTreeMap::from([(root.to_owned(), "root".to_owned())]);
        if let Some(file) = &self.native {
            entries[0]["runtime_pack"] = serde_json::Value::String(file.clone());
            if self.runtime_values {
                entries[0]["runtime_values"] =
                    serde_json::to_value(Path::new(file).with_extension("values.xra"))?;
            }
        }
        let mut roots = vec![shared.clone()];
        let panels = self.program.plan.panels();
        let mut mounted = if self.program.plan.splits_root() || self.runtime_values {
            vec![shared.clone()]
        } else {
            Vec::new()
        };
        for unit in self.program.plan.units() {
            let key = &unit.name;
            let name = format!("{prefix}_{key}");
            let file = format!("{stem}_{key}.rs");
            unit_files.insert(root.with_file_name(&file), key.clone());
            let mut deps = vec![shared.clone()];
            deps.extend(
                unit.dependencies
                    .iter()
                    .filter(|key| !panels.contains(*key))
                    .map(|key| format!("{prefix}_{key}")),
            );
            entries.push(serde_json::json!({"crate":name,"file":file,"modules":unit.sources,"components":self.program.plan.symbols(key).collect::<Vec<_>>(),"dependencies":deps}));
            if panels.contains(key) {
                mounted.push(name);
            } else {
                roots.push(name);
            }
            rust.push((
                root.with_file_name(file),
                self.program
                    .units
                    .get(key)
                    .ok_or_else(|| CompilerError::Codegen(format!("Missing output for {key}")))?
                    .clone(),
            ));
        }
        entries.push(
            serde_json::json!({"crate":prefix,"file":format!("{stem}.rs"),"dependencies":roots}),
        );
        rust.push((root.to_owned(), self.program.root.clone()));
        if let Some(mounts) = &self.program.mounts {
            let file = format!("{stem}_mounts.rs");
            rust.push((root.with_file_name(&file), mounts.clone()));
            entries.push(serde_json::json!({"crate":format!("{prefix}_mounts"),"file":file,"dependencies":mounted,"launcher":true}));
        }
        if let Some(parameters) = &self.program.parameters {
            let file = format!("{stem}.values.rs");
            rust.push((root.with_file_name(&file), parameters.clone()));
            entries.push(serde_json::json!({"crate":format!("{prefix}_values"),"file":file,"dependencies":[],"launcher":true,"data":format!("{stem}.rs.values.json")}));
        }
        let manifest = serde_json::to_vec_pretty(
            &serde_json::json!({"version":1,"root":prefix,"units":entries}),
        )?;
        let values = if self.program.parameters.is_some() {
            Some((
                root.with_added_extension("values.json"),
                serde_json::to_vec(&self.program.value_data())
                    .map_err(|e| CompilerError::Resources(e.to_string()))?,
            ))
        } else {
            None
        };
        Ok(Outputs {
            rust,
            unit_files,
            manifest,
            values,
        })
    }
}
