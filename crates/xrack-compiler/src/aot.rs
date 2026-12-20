//! AOT compilation with explicit Rust crate boundaries. Other build systems
//! can consume the same ordered plan without parsing Rust or invoking Bazel.
use super::*;
use codegen::units::{CompilationPlan, GeneratedUnits, UnitSpec};

pub struct Options<'a> {
    pub component: &'a str,
    pub prefix: &'a str,
    pub units: &'a [String],
    pub budget: usize,
    pub pack: Option<&'a str>,
}

pub struct Compilation {
    pub program: GeneratedUnits,
    prefix: String,
    pack: Option<String>,
}

pub struct Outputs {
    pub rust: Vec<(PathBuf, TokenStream)>,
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
    let entry = Path::new(filename);
    let specs = declared_units(entry, options.units)?;
    let raw = parse(source).map_err(|errors| ir::modules::ModuleError::syntax(entry, errors))?;
    let mut doc = ir::modules::resolve_modular_document(raw, entry, sources)?;
    select_component(&mut doc, options.component)?;
    let (module, translations) = prepare(&doc, filename, assets, &BTreeMap::new())?;
    let plan =
        CompilationPlan::build(&module, &specs, options.budget).map_err(CompilerError::Codegen)?;
    let resources = resolve_assets(&module, entry, assets).map_err(CompilerError::Resources)?;
    let program = codegen::units::generate(
        &module,
        &resources,
        translations.catalog.as_ref(),
        entry,
        options.prefix,
        if separate_values {
            plan.with_separate_values()
        } else {
            plan
        },
        options.pack,
    )
    .map_err(CompilerError::Codegen)?;
    for message in anchor_warning_messages(&doc, filename) {
        eprintln!("warning: {message}");
    }
    Ok(Compilation {
        program,
        prefix: options.prefix.into(),
        pack: options.pack.map(str::to_owned),
    })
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
        let mut roots = vec![shared.clone()];
        for unit in self.program.plan.units() {
            let key = &unit.name;
            let name = format!("{prefix}_{key}");
            let file = format!("{stem}_{key}.rs");
            let mut deps = vec![shared.clone()];
            deps.extend(
                unit.dependencies
                    .iter()
                    .map(|key| format!("{prefix}_{key}")),
            );
            entries.push(serde_json::json!({"crate":name,"file":file,"modules":unit.sources,"dependencies":deps}));
            roots.push(name);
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
            manifest,
            values,
        })
    }
}
