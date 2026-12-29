use crate::semantic;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{Component, Path, PathBuf},
    sync::LazyLock,
};
use xrack_parser::{ast, parse};
use xrack_syntax::module_manifest::{MANIFEST_FILE, ModuleManifest};

pub fn read_package_manifest(path: &Path) -> Result<ModuleManifest, String> {
    let contents =
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let manifest: ModuleManifest =
        serde_json::from_str(&contents).map_err(|error| format!("{}: {error}", path.display()))?;
    manifest.validate()?;
    Ok(manifest)
}

/// The source file that provides the exported declarations for an import.
pub fn package_entry(path: &Path) -> Result<Option<PathBuf>, String> {
    if path.file_name().and_then(|name| name.to_str()) != Some(MANIFEST_FILE) {
        return Ok(None);
    }
    let parent = path.parent().ok_or("module manifest has no directory")?;
    let manifest = read_package_manifest(path)?;
    ModuleManifest::resolve(parent, &manifest.entry).map(Some)
}

/// Search roots for imports such as `xrack/ui/canvas.xr` from an installed SDK.
pub fn import_search_roots(relative: &Path) -> Vec<PathBuf> {
    if !is_search_path(relative) {
        return Vec::new();
    }
    static INSTALLED_SHARE: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
        let executable = env::current_exe().ok()?.canonicalize().ok()?;
        let share = executable.parent()?.parent()?.join("share");
        share.join("xrack/ui").is_dir().then_some(share)
    });
    let mut roots = Vec::new();
    if let Some(paths) = env::var_os("XRACK_IMPORT_PATH") {
        roots.extend(env::split_paths(&paths).filter(|root| !root.as_os_str().is_empty()));
    }
    roots.extend(INSTALLED_SHARE.iter().cloned());
    roots
}

fn is_search_path(path: &Path) -> bool {
    path.components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

pub const IMPORT_MAP_FILE: &str = "xrack-imports.json";

/// Discover checked interface files from local Cargo dependencies without
/// invoking Cargo, running a build script or loading a native library.
fn cargo_items(
    file: &Path,
    mut track: impl FnMut(&Path) -> bool,
    available: impl Fn(&Path) -> bool,
) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    let Some(root) = file
        .ancestors()
        .skip(1)
        .find(|p| p.join("Cargo.toml").is_file())
    else {
        return out;
    };
    let manifest = root.join("Cargo.toml");
    if !track(&manifest) {
        return out;
    }
    let Some(doc) = fs::read_to_string(&manifest)
        .ok()
        .and_then(|s| s.parse::<toml::Table>().ok())
    else {
        return out;
    };
    let Some(deps) = doc.get("dependencies").and_then(toml::Value::as_table) else {
        return out;
    };
    // Workspace paths are relative to the declaring manifest. Only a
    // member's explicit workspace=true dependencies are visible to it.
    let inherited =
        |d: &toml::Value| d.get("workspace").and_then(toml::Value::as_bool) == Some(true);
    let workspace = doc
        .get("package")
        .and_then(|p| p.get("workspace"))
        .and_then(toml::Value::as_str)
        .map(|p| root.join(p));
    let mut shared = None;
    if deps.values().any(inherited) {
        let candidates = workspace
            .as_deref()
            .into_iter()
            .chain(root.ancestors().take_while(|_| workspace.is_none()));
        for dir in candidates {
            let path = dir.join("Cargo.toml");
            if !path.is_file() {
                continue;
            }
            if !track(&path) {
                break;
            }
            let Some(manifest) = fs::read_to_string(path)
                .ok()
                .and_then(|s| s.parse::<toml::Table>().ok())
            else {
                break;
            };
            if let Some(table) = manifest.get("workspace") {
                shared = table
                    .get("dependencies")
                    .and_then(toml::Value::as_table)
                    .map(|deps| (dir, deps.clone()));
                break;
            }
        }
    }
    for (local, dep) in deps {
        let (base, dep) = if inherited(dep) {
            let Some((dir, deps)) = &shared else { continue };
            let Some(dep) = deps.get(local) else { continue };
            (*dir, dep)
        } else {
            (root, dep)
        };
        let Some(dir) = dep.get("path").and_then(toml::Value::as_str) else {
            continue;
        };
        let package = dep
            .get("package")
            .and_then(toml::Value::as_str)
            .unwrap_or(local);
        if !package
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            continue;
        }
        let name = format!("{package}.xr");
        let entry = base.join(dir).join("ui").join(&name);
        if available(&entry) {
            out.insert(name, entry);
        }
    }
    out
}

pub fn project_imports(file: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    project_imports_with(file, Path::is_file)
}

/// Also consider interfaces that exist only as in-memory editor buffers.
pub fn project_imports_with(
    file: &Path,
    available: impl Fn(&Path) -> bool,
) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut imports = cargo_items(file, |_| true, available);
    imports.extend(mapped_imports(file)?);
    Ok(imports)
}

/// Optional aliases used by editors and hosts that do not run Cargo. An
/// alias is a single .xr filename. Targets are relative to the map itself.
fn mapped_imports(file: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let parent = file.parent().unwrap_or_else(|| Path::new("."));
    let map = parent.join(IMPORT_MAP_FILE);
    let bytes = match fs::read(&map) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(err) => return Err(format!("{}: {err}", map.display())),
    };
    let bindings = parse_import_map(&bytes).map_err(|err| format!("{}: {err}", map.display()))?;
    Ok(bindings
        .into_iter()
        .map(|(alias, path)| (alias, parent.join(path)))
        .collect())
}

/// Parse an explicit xrack-imports.json without performing any I/O. Targets
/// are relative to the map. Hosts still enforce their own path permissions.
pub fn parse_import_map(bytes: &[u8]) -> Result<BTreeMap<String, PathBuf>, String> {
    let bindings: BTreeMap<String, PathBuf> =
        serde_json::from_slice(bytes).map_err(|err| err.to_string())?;
    for (alias, path) in &bindings {
        if alias.contains(['/', '\\', ':'])
            || !alias.ends_with(".xr")
            || path.is_absolute()
            || path.extension().is_none_or(|ext| ext != "xr")
        {
            return Err(format!(
                "expected an .xr filename and a relative .xr target for {alias}"
            ));
        }
    }
    Ok(bindings)
}

/// Resolve a relative import, keeping the source directory ahead of SDK roots.
pub fn resolve_import_path(
    file: &Path,
    relative: &Path,
    available: impl Fn(&Path) -> bool,
) -> PathBuf {
    resolve_import_path_with_ui(file, relative, None, available, |_| true).unwrap_or_else(|_| {
        file.parent()
            .unwrap_or_else(|| Path::new("."))
            .join(relative)
    })
}

fn resolve_import_path_with_ui(
    file: &Path,
    relative: &Path,
    ui_modules: Option<&Path>,
    available: impl Fn(&Path) -> bool,
    mut track_map: impl FnMut(&Path) -> bool,
) -> Result<PathBuf, String> {
    let parent = file.parent().unwrap_or(Path::new("."));
    let local = parent.join(relative);
    if available(&local) {
        return Ok(local);
    }
    if relative.components().count() == 1 && relative.extension().is_some_and(|ext| ext == "xr") {
        // A Cargo build uses the dependency's actual interface in preference
        // to the copy available to the editor before the first build.
        if let Some(files) = env::var_os("XRACK_ITEM_FILES")
            && let Some(entry) =
                env::split_paths(&files).find(|path| path.file_name() == Some(relative.as_os_str()))
        {
            return Ok(entry);
        }
        let map = parent.join(IMPORT_MAP_FILE);
        if map.is_file()
            && track_map(&map)
            && let Some(target) = mapped_imports(file)?.remove(relative.to_string_lossy().as_ref())
        {
            return Ok(target);
        }
        if let Some(target) = cargo_items(file, &mut track_map, &available)
            .remove(relative.to_string_lossy().as_ref())
        {
            return Ok(target);
        }
    }
    let packaged = ui_modules
        .zip(relative.strip_prefix("xrack/ui").ok())
        .filter(|(_, module)| is_search_path(module))
        .map(|(directory, module)| directory.join(module));
    let search = import_search_roots(relative)
        .into_iter()
        .map(|root| root.join(relative));
    Ok(packaged
        .into_iter()
        .chain(search)
        .find(|path| available(path))
        .unwrap_or(local))
}

#[derive(Debug)]
pub enum ModuleError {
    Diagnostics {
        filename: String,
        diagnostics: Vec<ast::Diagnostic>,
        syntax: bool,
    },
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

impl ModuleError {
    fn at(file: &Path, span: ast::Span, message: impl Into<String>) -> Self {
        Self::Diagnostics {
            filename: file.to_string_lossy().into_owned(),
            diagnostics: vec![ast::Diagnostic {
                span,
                message: message.into(),
            }],
            syntax: false,
        }
    }

    pub fn syntax(file: &Path, diagnostics: Vec<ast::Diagnostic>) -> Self {
        Self::Diagnostics {
            filename: file.to_string_lossy().into_owned(),
            diagnostics,
            syntax: true,
        }
    }
}

/// Portable identity relative to the entry document. This uses logical import
/// paths, not sandbox symlinks or the location of the checkout on disk.
pub fn module_key(entry: &Path, file: &Path) -> String {
    fn clean(path: &Path) -> PathBuf {
        let mut result = PathBuf::new();
        for part in path.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir if result.file_name().is_some() => {
                    result.pop();
                }
                part => result.push(part),
            }
        }
        result
    }
    let base = clean(entry.parent().unwrap_or(Path::new("")));
    relative_directory(&base, &clean(file))
        .to_string_lossy()
        .replace('\\', "/")
}

/// Separate compilation needs a stable disambiguator even if an unrelated
/// dependency inserts declarations earlier in traversal order. As with the
/// ordinary allocator, used_names checks every candidate for collisions.
fn module_number(key: &str) -> u64 {
    key.bytes().fold(0xcbf29ce484222325, |v, b| {
        (v ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

pub fn resolve_modular_document(
    entry: ast::Document,
    file: &Path,
    declared_sources: Option<&[PathBuf]>,
) -> Result<ast::Document, ModuleError> {
    resolve(
        entry,
        file,
        declared_sources,
        SourceLookup {
            cache: None,
            modular: true,
            widget_library: false,
            buffers: &BTreeMap::new(),
            parsed: None,
            imports: None,
            ui_modules: None,
        },
        &mut BTreeMap::new(),
        None,
    )
}

/// Resolve imports with optional editor buffers and source provenance.
/// `inputs` also records attempted reads so failed imports can be invalidated.
pub fn resolve_document(
    entry: ast::Document,
    file: &Path,
    declared_sources: Option<&[PathBuf]>,
    buffers: &BTreeMap<PathBuf, &str>,
    inputs: &mut BTreeMap<PathBuf, ast::Span>,
    source_files: Option<&mut Vec<PathBuf>>,
) -> Result<ast::Document, ModuleError> {
    resolve(
        entry,
        file,
        declared_sources,
        SourceLookup {
            cache: None,
            modular: false,
            widget_library: false,
            buffers,
            parsed: None,
            imports: None,
            ui_modules: None,
        },
        inputs,
        source_files,
    )
}

/// Resolve `xrack/ui/...` against the host's installed directory after local imports.
pub fn resolve_document_with_ui_modules(
    entry: ast::Document,
    file: &Path,
    buffers: &BTreeMap<PathBuf, &str>,
    inputs: &mut BTreeMap<PathBuf, ast::Span>,
    ui_modules: &Path,
) -> Result<ast::Document, ModuleError> {
    resolve(
        entry,
        file,
        None,
        SourceLookup {
            cache: None,
            modular: false,
            widget_library: false,
            buffers,
            parsed: None,
            imports: None,
            ui_modules: Some(ui_modules),
        },
        inputs,
        None,
    )
}

/// Resolve editor imports against a single set of parsed source snapshots.
pub fn resolve_indexed_document(
    entry: ast::Document,
    file: &Path,
    parsed: &BTreeMap<PathBuf, &ast::Document>,
    inputs: &mut BTreeMap<PathBuf, ast::Span>,
    source_files: &mut Vec<PathBuf>,
) -> Result<ast::Document, ModuleError> {
    resolve(
        entry,
        file,
        None,
        SourceLookup {
            cache: None,
            modular: false,
            widget_library: false,
            buffers: &BTreeMap::new(),
            parsed: Some(parsed),
            imports: None,
            ui_modules: None,
        },
        inputs,
        Some(source_files),
    )
}

/// Canonical source paths and the exact dependency chosen for each import
/// spelling. Populated by a host that owns its workspace and file budgets.
pub type ResolvedImports = BTreeMap<PathBuf, BTreeMap<String, PathBuf>>;

/// Resolve an immutable, prevalidated local source graph. No SDK roots,
/// environment overrides, package manifests or on-disk files are consulted.
/// This also prevents the resolver from seeing a different mapping from
/// the one that was used to identify the caller's snapshot.
pub fn resolve_snapshot_document(
    entry: ast::Document,
    file: &Path,
    parsed: &BTreeMap<PathBuf, &ast::Document>,
    imports: &ResolvedImports,
    source_files: &mut Vec<PathBuf>,
) -> Result<ast::Document, ModuleError> {
    resolve(
        entry,
        file,
        None,
        SourceLookup {
            cache: None,
            modular: false,
            widget_library: false,
            buffers: &BTreeMap::new(),
            parsed: Some(parsed),
            imports: Some(imports),
            ui_modules: None,
        },
        &mut BTreeMap::new(),
        Some(source_files),
    )
}

/// Resolve the selected SDK modules together, preserving public Rust names.
/// Private names remain local to their source module as in normal XR imports.
pub fn resolve_widget_library(
    entry: ast::Document,
    file: &Path,
    parsed: &BTreeMap<PathBuf, &ast::Document>,
) -> Result<ast::Document, ModuleError> {
    let mut sources = vec![file.to_owned()];
    resolve(
        entry,
        file,
        None,
        SourceLookup {
            cache: None,
            modular: false,
            widget_library: true,
            buffers: &BTreeMap::new(),
            parsed: Some(parsed),
            imports: None,
            ui_modules: None,
        },
        &mut BTreeMap::new(),
        Some(&mut sources),
    )
}

/// Per-window cache of unmodified syntax trees. A hit still resolves names,
/// rebases resources and validates the entire document for this generation.
#[derive(Default)]
pub struct ParseCache {
    documents: BTreeMap<PathBuf, (String, ast::Document)>,
}

impl ParseCache {
    fn parse(
        &mut self,
        key: &Path,
        file: &Path,
        source: &str,
    ) -> Result<ast::Document, ModuleError> {
        if let Some((previous, document)) = self.documents.get(key)
            && previous == source
        {
            return Ok(document.clone());
        }
        let parsed = parse(source).map_err(|errors| ModuleError::syntax(file, errors))?;
        self.documents
            .insert(key.to_owned(), (source.to_owned(), parsed.clone()));
        Ok(parsed)
    }

    /// Resolve one live editor snapshot. Cache only inputs reached on this
    /// traversal, including when a newly edited dependency fails to parse.
    pub fn resolve(
        &mut self,
        source: &str,
        file: &Path,
        buffers: &BTreeMap<PathBuf, &str>,
        inputs: &mut BTreeMap<PathBuf, ast::Span>,
    ) -> Result<ast::Document, ModuleError> {
        self.resolve_cached(source, file, buffers, inputs, None, false)
    }

    /// Recheck the current action's declared imports even on an AST hit.
    pub fn resolve_modular(
        &mut self,
        source: &str,
        file: &Path,
        declared: Option<&[PathBuf]>,
    ) -> Result<ast::Document, ModuleError> {
        self.resolve_cached(
            source,
            file,
            &BTreeMap::new(),
            &mut BTreeMap::new(),
            declared,
            true,
        )
    }

    fn resolve_cached(
        &mut self,
        source: &str,
        file: &Path,
        buffers: &BTreeMap<PathBuf, &str>,
        inputs: &mut BTreeMap<PathBuf, ast::Span>,
        declared: Option<&[PathBuf]>,
        modular: bool,
    ) -> Result<ast::Document, ModuleError> {
        let key = normalize_source_path(file);
        let entry = self.parse(&key, file, source)?;
        let result = resolve(
            entry,
            file,
            declared,
            SourceLookup {
                cache: Some(self),
                modular,
                widget_library: false,
                buffers,
                parsed: None,
                imports: None,
                ui_modules: None,
            },
            inputs,
            None,
        );
        self.documents
            .retain(|path, _| path == &key || inputs.contains_key(path));
        result
    }
}

struct SourceLookup<'a> {
    cache: Option<&'a mut ParseCache>,
    modular: bool,
    widget_library: bool,
    buffers: &'a BTreeMap<PathBuf, &'a str>,
    parsed: Option<&'a BTreeMap<PathBuf, &'a ast::Document>>,
    imports: Option<&'a ResolvedImports>,
    ui_modules: Option<&'a Path>,
}

impl SourceLookup<'_> {
    fn key(&self, path: &Path) -> PathBuf {
        if self.imports.is_some() {
            path.to_owned()
        } else {
            normalize_source_path(path)
        }
    }
}

fn resolve(
    entry: ast::Document,
    file: &Path,
    declared_sources: Option<&[PathBuf]>,
    lookup: SourceLookup<'_>,
    inputs: &mut BTreeMap<PathBuf, ast::Span>,
    source_files: Option<&mut Vec<PathBuf>>,
) -> Result<ast::Document, ModuleError> {
    if let Some(extra) = entry.translations.get(1) {
        return Err(ModuleError::at(
            file,
            extra.span,
            "only one translation catalog can be declared",
        ));
    }
    if entry.imports.is_empty() {
        return Ok(entry);
    }
    let directory = file
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let base = if source_files.is_some() {
        lookup.key(directory)
    } else {
        directory.canonicalize().map_err(|source| ModuleError::Io {
            path: file.into(),
            source,
        })?
    };
    let declared = declared_sources
        .map(|sources| {
            sources
                .iter()
                .map(|path| {
                    path.canonicalize().map_err(|source| ModuleError::Io {
                        path: path.clone(),
                        source,
                    })
                })
                .collect::<Result<BTreeSet<_>, _>>()
        })
        .transpose()?;
    let locations = source_files
        .as_deref()
        .into_iter()
        .flatten()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let mut loader = Loader {
        lookup,
        inputs,
        source_files,
        locations,
        base,
        declared,
        active: BTreeSet::new(),
        exports: BTreeMap::new(),
        used_names: BTreeSet::new(),
        public_records: BTreeMap::new(),
        entry_path: file.to_owned(),
        next_module: 0,
        components: Vec::new(),
        records: Vec::new(),
        fonts: Vec::new(),
        global_symbols: BTreeSet::new(),
    };
    loader.active.insert(loader.lookup.key(file));
    let translations = entry.translations.clone();
    loader.resolve(entry, file, None)?;
    Ok(ast::Document {
        source_files: loader.locations,
        imports: Vec::new(),
        fonts: loader.fonts,
        translations,
        records: loader.records,
        components: loader.components,
    })
}

/// Canonicalize existing paths and preserve paths of new editor files.
pub fn normalize_source_path(path: &Path) -> PathBuf {
    if let Ok(path) = path.canonicalize() {
        return path;
    }
    if let Some((parent, filename)) = path.parent().zip(path.file_name()) {
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        return normalize_source_path(parent).join(filename);
    }
    path.to_owned()
}

struct Loader<'a> {
    lookup: SourceLookup<'a>,
    inputs: &'a mut BTreeMap<PathBuf, ast::Span>,
    source_files: Option<&'a mut Vec<PathBuf>>,
    locations: Vec<String>,
    base: PathBuf,
    declared: Option<BTreeSet<PathBuf>>,
    active: BTreeSet<PathBuf>,
    exports: BTreeMap<PathBuf, BTreeMap<String, String>>,
    used_names: BTreeSet<String>,
    // Reserve directly imported, unaliased record names for the host API.
    // Private records and aliases still have module-scoped symbols.
    public_records: BTreeMap<PathBuf, BTreeSet<String>>,
    entry_path: PathBuf,
    next_module: u64,
    components: Vec<ast::Component>,
    records: Vec<ast::RecordDef>,
    fonts: Vec<ast::FontImport>,
    global_symbols: BTreeSet<String>,
}

impl Loader<'_> {
    fn resolve(
        &mut self,
        doc: ast::Document,
        file: &Path,
        entry_import: Option<ast::Span>,
    ) -> Result<BTreeMap<String, String>, ModuleError> {
        let entry = entry_import.is_none();
        if !entry && let Some(declaration) = doc.translations.first() {
            return Err(ModuleError::at(
                file,
                declaration.span,
                "declare the translation catalog in the entry file",
            ));
        }
        let mut names = BTreeMap::new();
        let mut exports = BTreeMap::new();
        let mut local_names = BTreeSet::new();
        let stable = self
            .lookup
            .modular
            .then(|| module_number(&module_key(&self.entry_path, file)));
        let direct = self.public_records.get(&self.lookup.key(file));
        let components = doc
            .components
            .iter()
            .map(|c| (&c.name, c.span, c.exported, "component"));
        let records = doc
            .records
            .iter()
            .map(|r| (&r.name, r.span, r.exported, "record"));
        for (name, span, exported, kind) in components.chain(records) {
            if semantic::is_builtin(name) {
                return Err(ModuleError::at(
                    file,
                    span,
                    format!("{kind} name `{name}` conflicts with a built-in element"),
                ));
            }
            if !local_names.insert(semantic::rust_name(name)) {
                return Err(ModuleError::at(
                    file,
                    span,
                    format!("duplicate {kind} `{name}`"),
                ));
            }
            let host_record =
                kind == "record" && exported && direct.is_some_and(|set| set.contains(name));
            let symbol = if host_record && !self.used_names.contains(&semantic::rust_name(name)) {
                self.used_names.insert(semantic::rust_name(name));
                name.clone()
            } else if entry || (self.lookup.widget_library && exported) {
                if !self.used_names.insert(semantic::rust_name(name)) {
                    return Err(ModuleError::at(
                        file,
                        span,
                        format!("ambiguous widget export `{name}`"),
                    ));
                }
                name.clone()
            } else {
                let mut number = stable.unwrap_or(self.next_module);
                loop {
                    let candidate = format!("XrImport{number}-{name}");
                    number = number.wrapping_add(1);
                    if stable.is_none() {
                        self.next_module = number;
                    }
                    if self.used_names.insert(semantic::rust_name(&candidate)) {
                        break candidate;
                    }
                }
            };
            names.insert(name.clone(), symbol.clone());
            if exported {
                exports.insert(name.clone(), symbol);
            }
        }

        // Resolve paths before descending. The entry may import a shared
        // record after an earlier component has already imported its file.
        let mut imports = Vec::with_capacity(doc.imports.len());
        for import in doc.imports {
            let diagnostic = |message| ModuleError::at(file, import.span, message);
            let path: String = serde_json::from_str(&import.path)
                .map_err(|error| diagnostic(format!("invalid import path: {error}")))?;
            let relative = Path::new(&path);
            let packaged =
                relative.file_name().and_then(|name| name.to_str()) == Some(MANIFEST_FILE);
            if relative.is_absolute()
                || (!packaged
                    && !crate::game_module::is_kit(relative)
                    && relative.extension().and_then(|ext| ext.to_str()) != Some("xr"))
            {
                return Err(diagnostic(
                    "imports require a relative .xr path or xrack-module.json".into(),
                ));
            }
            let requested = if let Some(imports) = self.lookup.imports {
                if packaged || relative.extension().is_none_or(|ext| ext != "xr") {
                    return Err(diagnostic(
                        "snapshot imports must be local .xr files".into(),
                    ));
                }
                imports
                    .get(file)
                    .and_then(|edges| edges.get(&path))
                    .cloned()
                    .ok_or_else(|| diagnostic(format!("{path:?} is missing from the snapshot")))?
            } else {
                resolve_import_path_with_ui(
                    file,
                    relative,
                    self.lookup.ui_modules,
                    |path| {
                        let normalized = normalize_source_path(path);
                        if let Some(declared) = &self.declared {
                            return declared.contains(&normalized);
                        }
                        self.lookup.buffers.contains_key(&normalized)
                            || self
                                .lookup
                                .parsed
                                .is_some_and(|parsed| parsed.contains_key(&normalized))
                            || path.is_file()
                    },
                    |map| {
                        let path = normalize_source_path(map);
                        if self
                            .declared
                            .as_ref()
                            .is_some_and(|declared| !declared.contains(&path))
                        {
                            return false;
                        }
                        self.inputs
                            .entry(path)
                            .or_insert(entry_import.unwrap_or(import.span));
                        true
                    },
                )
                .map_err(diagnostic)?
            };
            let entry_import = entry_import.unwrap_or(import.span);
            let input = if packaged {
                let manifest_path = normalize_source_path(&requested);
                self.inputs
                    .entry(manifest_path.clone())
                    .or_insert(entry_import);
                if self
                    .declared
                    .as_ref()
                    .is_some_and(|declared| !declared.contains(&manifest_path))
                {
                    return Err(diagnostic(format!(
                        "{path:?} is not declared in xr_ui_library(sources = [...])"
                    )));
                }
                package_entry(&requested)
                    .map_err(diagnostic)?
                    .ok_or_else(|| diagnostic(format!("{path:?} has no module entry")))?
            } else {
                requested
            };
            let canonical = self.lookup.key(&input);
            self.inputs.entry(canonical.clone()).or_insert(entry_import);
            if self.lookup.parsed.is_none() && !self.lookup.buffers.contains_key(&canonical) {
                input
                    .canonicalize()
                    .map_err(|error| diagnostic(format!("could not open {path:?}: {error}")))?;
            }
            if self.active.contains(&canonical) {
                return Err(diagnostic(format!("cyclic import of {path:?}")));
            }
            if self
                .declared
                .as_ref()
                .is_some_and(|inputs| !inputs.contains(&canonical))
            {
                return Err(diagnostic(format!(
                    "{path:?} is not declared in xr_ui_library(sources = [...])"
                )));
            }
            if entry && !self.lookup.widget_library {
                let public = self.public_records.entry(canonical.clone()).or_default();
                public.extend(
                    import
                        .names
                        .iter()
                        .filter(|n| n.alias.is_none())
                        .map(|n| n.name.clone()),
                );
            }
            imports.push((import, path, entry_import, input, canonical));
        }
        for (import, path, entry_import, input, canonical) in imports {
            let diagnostic = |message| ModuleError::at(file, import.span, message);
            if !self.exports.contains_key(&canonical) {
                self.active.insert(canonical.clone());
                let dependency = if let Some(parsed) = self.lookup.parsed {
                    parsed
                        .get(&canonical)
                        .map(|document| (*document).clone())
                        .ok_or_else(|| {
                            diagnostic(format!("{path:?} has no valid indexed source"))
                        })?
                } else {
                    let disk;
                    let source = if let Some(source) = self.lookup.buffers.get(&canonical) {
                        *source
                    } else {
                        disk = fs::read_to_string(&canonical).map_err(|error| {
                            diagnostic(format!("could not read {path:?}: {error}"))
                        })?;
                        &disk
                    };
                    let kit;
                    let source = if crate::game_module::is_kit(&input) {
                        kit = crate::game_module::source(source)
                            .map_err(|err| diagnostic(format!("{path}: {err}")))?;
                        &kit
                    } else {
                        source
                    };
                    if let Some(cache) = self.lookup.cache.as_deref_mut() {
                        cache.parse(&canonical, &input, source)?
                    } else {
                        parse(source)
                            .map_err(|diagnostics| ModuleError::syntax(&input, diagnostics))?
                    }
                };
                let exports = self.resolve(dependency, &input, Some(entry_import))?;
                self.active.remove(&canonical);
                self.exports.insert(canonical.clone(), exports);
            }
            for name in import.names {
                let symbol = self.exports[&canonical].get(&name.name).ok_or_else(|| {
                    diagnostic(format!("{path:?} does not export `{}`", name.name))
                })?;
                let local = name.alias.as_ref().unwrap_or(&name.name);
                if !local_names.insert(semantic::rust_name(local)) {
                    return Err(diagnostic(format!(
                        "duplicate component or import name `{local}`"
                    )));
                }
                names.insert(local.clone(), symbol.clone());
            }
        }

        let asset_prefix = if entry || self.source_files.is_some() {
            PathBuf::new()
        } else {
            let directory = file
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let actual = directory.canonicalize().map_err(|source| ModuleError::Io {
                path: file.into(),
                source,
            })?;
            relative_directory(&self.base, &actual)
        };
        if let Some(files) = &mut self.source_files {
            files.push(self.lookup.key(file));
        }
        self.locations.push(file.to_string_lossy().into_owned());
        let source = self.locations.len();
        for mut font in doc.fonts {
            rebase_asset(&mut font.path, &asset_prefix);
            font.filename = Some(file.to_string_lossy().into_owned());
            self.fonts.push(font);
        }
        for mut record in doc.records {
            record.span.source = source;
            if names[&record.name] != record.name {
                record.declaration_name = Some(record.name.clone());
            }
            record.name = names[&record.name].clone();
            for variant in &mut record.variants {
                variant.span.source = source;
            }
            for field in record.fields.iter_mut().chain(
                record
                    .variants
                    .iter_mut()
                    .flat_map(|variant| &mut variant.fields),
            ) {
                field.span.source = source;
                field.type_span.source = source;
                if let ast::Type::Record(name) = &field.ty
                    && !names.contains_key(name.as_ref())
                {
                    return Err(ModuleError::at(
                        file,
                        field.span,
                        format!("unknown record type `{name}`"),
                    ));
                }
                rewrite_record_type(&mut field.ty, &names);
            }
            self.records.push(record);
        }
        for component in &doc.components {
            if component.global {
                self.global_symbols.insert(names[&component.name].clone());
            }
        }
        let globals: BTreeMap<_, _> = names
            .iter()
            .filter(|(_, resolved)| self.global_symbols.contains(*resolved))
            .map(|(name, resolved)| (name.clone(), resolved.clone()))
            .collect();
        for mut component in doc.components {
            component.span.source = source;
            component.base_span.source = source;
            component.name = names[&component.name].clone();
            component.exported &= entry || self.lookup.widget_library;
            component.filename = Some(file.to_string_lossy().into_owned());
            if component.base != "Object" || names.contains_key("Object") {
                rewrite_type(&mut component.base, &names, file, component.base_span)?;
            }
            rewrite_members(&mut component.members, &names, &asset_prefix, file, source)?;
            rewrite_global_members(&mut component.members, &globals);
            self.components.push(component);
        }
        Ok(exports)
    }
}

fn rewrite_record_type(ty: &mut ast::Type, names: &BTreeMap<String, String>) {
    if let ast::Type::Record(name) | ast::Type::RecordList(name) = ty {
        if let Some(symbol) = names.get(name.as_ref()) {
            *name = symbol.as_str().into();
        } else if let Some(symbol) = name.strip_suffix("Handle").and_then(|base| names.get(base)) {
            *name = crate::dynamic::handle_type(symbol).into();
        }
    }
}

fn relative_directory(base: &Path, directory: &Path) -> PathBuf {
    let common = base
        .components()
        .zip(directory.components())
        .take_while(|(a, b)| a == b)
        .count();
    let mut path: PathBuf = std::iter::repeat_n("..", base.components().count() - common).collect();
    path.extend(directory.components().skip(common));
    path
}

fn rewrite_type(
    name: &mut String,
    names: &BTreeMap<String, String>,
    file: &Path,
    span: ast::Span,
) -> Result<(), ModuleError> {
    if let Some(symbol) = names.get(name) {
        *name = symbol.clone();
    } else if !semantic::is_builtin(name) {
        return Err(ModuleError::at(
            file,
            span,
            format!("component or element `{name}` is not in scope"),
        ));
    }
    Ok(())
}

fn rewrite_members(
    members: &mut [ast::Member],
    names: &BTreeMap<String, String>,
    asset_prefix: &Path,
    file: &Path,
    source: usize,
) -> Result<(), ModuleError> {
    for member in members {
        match member {
            ast::Member::Property(property) => {
                property.span.source = source;
                property.type_span.source = source;
                rewrite_record_type(&mut property.ty, names);
                if let Some(value) = &mut property.value {
                    rewrite_expr(value, asset_prefix, names, source);
                }
            }
            ast::Member::Binding(binding) => {
                binding.span.source = source;
                rewrite_expr(&mut binding.value, asset_prefix, names, source);
            }
            ast::Member::Handler(handler) => {
                handler.span.source = source;
                for span in &mut handler.parameter_spans {
                    span.source = source;
                }
                rewrite_statements(&mut handler.statements, asset_prefix, names, source);
                if let Some(value) = &mut handler.result {
                    rewrite_expr(value, asset_prefix, names, source);
                }
            }
            ast::Member::Element(element) => {
                element.span.source = source;
                element.type_span.source = source;
                rewrite_type(&mut element.ty, names, file, element.type_span)?;
                if let Some(condition) = &mut element.condition {
                    rewrite_expr(condition, asset_prefix, names, source);
                }
                if let Some(arm) = &mut element.view_match {
                    rewrite_pattern_spans(&mut arm.pattern, source);
                    rewrite_expr(&mut arm.selector, asset_prefix, names, source);
                    if let Some(guard) = &mut arm.guard {
                        rewrite_expr(guard, asset_prefix, names, source);
                    }
                }
                if let Some(repeat) = &mut element.repeat {
                    repeat.item_span.source = source;
                    repeat.index_span.source = source;
                    rewrite_expr(&mut repeat.model, asset_prefix, names, source);
                }
                rewrite_members(&mut element.members, names, asset_prefix, file, source)?;
            }
            ast::Member::Callback(callback) => {
                callback.span.source = source;
                for span in &mut callback.parameter_type_spans {
                    span.source = source;
                }
                if let Some(span) = &mut callback.result_type_span {
                    span.source = source;
                }
                if let Some(span) = &mut callback.alias_span {
                    span.source = source;
                }
                for parameter in &mut callback.parameters {
                    rewrite_record_type(&mut parameter.ty, names);
                }
                if let Some(result) = &mut callback.return_type {
                    rewrite_record_type(result, names);
                }
            }
            ast::Member::Children(span) | ast::Member::SlotMarker { span, .. } => {
                span.source = source
            }
            ast::Member::SlotFill {
                members,
                parameters,
                span,
                ..
            } => {
                span.source = source;
                for (_, name_span) in parameters {
                    name_span.source = source;
                }
                rewrite_members(members, names, asset_prefix, file, source)?;
            }
            ast::Member::Animation(animation) => {
                rewrite_animation(animation, asset_prefix, names, source);
            }
            ast::Member::States(block) => {
                block.span.source = source;
                for state in &mut block.states {
                    state.span.source = source;
                    if let Some(condition) = &mut state.when {
                        rewrite_expr(condition, asset_prefix, names, source);
                    }
                    for change in &mut state.changes {
                        change.span.source = source;
                        rewrite_expr(&mut change.value, asset_prefix, names, source);
                    }
                    for animation in state
                        .transitions
                        .iter_mut()
                        .flat_map(|transition| &mut transition.animations)
                    {
                        rewrite_animation(animation, asset_prefix, names, source);
                    }
                }
            }
        }
    }
    Ok(())
}

fn rewrite_animation(
    animation: &mut ast::Animation,
    prefix: &Path,
    names: &BTreeMap<String, String>,
    source: usize,
) {
    animation.span.source = source;
    for option in &mut animation.options {
        option.span.source = source;
        if let ast::AnimationValue::Expression(value) = &mut option.value {
            rewrite_expr(value, prefix, names, source);
        }
    }
}

fn rebase_asset(spelling: &mut String, prefix: &Path) {
    if let Ok(url) = serde_json::from_str::<String>(spelling) {
        *spelling = serde_json::Value::String(rebased_asset(&url, prefix)).to_string();
    }
}

fn rebased_asset(url: &str, prefix: &Path) -> String {
    if url.is_empty() || Path::new(url).is_absolute() || url.contains(':') {
        return url.to_owned();
    }
    let path = prefix.join(url);
    let path = path.to_string_lossy();
    #[cfg(windows)]
    let path = path.replace('\\', "/");
    path.into()
}

fn rewrite_statements(
    statements: &mut [ast::Statement],
    prefix: &Path,
    names: &BTreeMap<String, String>,
    source: usize,
) {
    for statement in statements {
        match statement {
            ast::Statement::Match {
                selector,
                arms,
                span,
            } => {
                span.source = source;
                rewrite_expr(selector, prefix, names, source);
                for (pattern, body) in arms {
                    rewrite_pattern_spans(pattern, source);
                    rewrite_statements(body, prefix, names, source);
                }
            }
            ast::Statement::Jump { value, span, .. } => {
                span.source = source;
                if let Some(value) = value {
                    rewrite_expr(value, prefix, names, source);
                }
            }
            ast::Statement::Let {
                ty,
                type_span,
                value,
                span,
                name_span,
                ..
            } => {
                span.source = source;
                name_span.source = source;
                if let Some(ty) = ty {
                    rewrite_record_type(ty, names);
                }
                if let Some(span) = type_span {
                    span.source = source;
                }
                rewrite_expr(value, prefix, names, source);
            }
            ast::Statement::Assignment(assignment) => {
                assignment.span.source = source;
                rewrite_expr(&mut assignment.value, prefix, names, source);
            }
            ast::Statement::Call(call) => {
                call.span.source = source;
                for argument in &mut call.arguments {
                    rewrite_expr(argument, prefix, names, source);
                }
            }
            ast::Statement::If {
                condition,
                then_body,
                else_body,
                span,
            } => {
                span.source = source;
                rewrite_expr(condition, prefix, names, source);
                rewrite_statements(then_body, prefix, names, source);
                rewrite_statements(else_body, prefix, names, source);
            }
            ast::Statement::For {
                iteration,
                body,
                span,
            } => {
                span.source = source;
                iteration.item_span.source = source;
                iteration.index_span.source = source;
                rewrite_expr(&mut iteration.model, prefix, names, source);
                rewrite_statements(body, prefix, names, source);
            }
        }
    }
}

fn rewrite_expr(
    expr: &mut ast::Expr,
    prefix: &Path,
    names: &BTreeMap<String, String>,
    source: usize,
) {
    expr.span.source = source;
    use ast::ExprKind::*;
    match &mut expr.kind {
        ImageUrl(spelling)
        | MeshUrl(spelling)
        | MeshUrlWithOptions { path: spelling, .. }
        | EnvironmentUrl(spelling)
        | ShaderUrl(spelling)
        | MaterialShaderUrl(spelling)
        | SkyShaderUrl(spelling)
        | ParticleShapeUrl(spelling)
        | TextFile(spelling)
        | InstanceTableUrl(spelling)
        | SlicedImageUrl { path: spelling, .. } => rebase_asset(spelling, prefix),
        TextureUrl { path: spelling, .. } => {
            if let Ok(url) = serde_json::from_str::<String>(spelling) {
                let rebased: Result<_, std::convert::Infallible> =
                    xrack_syntax::texture_source::map_paths(&url, |path| {
                        Ok(rebased_asset(path, prefix))
                    });
                let Ok(rebased) = rebased;
                *spelling = serde_json::Value::String(rebased).to_string();
            }
        }
        Unary { value, .. } => rewrite_expr(value, prefix, names, source),
        Binary { left, right, .. } => {
            rewrite_expr(left, prefix, names, source);
            rewrite_expr(right, prefix, names, source);
        }
        Conditional { condition, yes, no } => {
            rewrite_expr(condition, prefix, names, source);
            rewrite_expr(yes, prefix, names, source);
            rewrite_expr(no, prefix, names, source);
        }
        Array(items) => {
            for item in items {
                rewrite_expr(item, prefix, names, source);
            }
        }
        Record { name, fields, base } => {
            if let Some(symbol) = names.get(name) {
                *name = symbol.clone();
            }
            for field in fields {
                field.span.source = source;
                rewrite_expr(&mut field.value, prefix, names, source);
            }
            if let Some(base) = base {
                rewrite_expr(base, prefix, names, source);
            }
        }
        Translation { arguments, .. } => {
            for argument in arguments {
                rewrite_expr(&mut argument.value, prefix, names, source);
            }
        }
        Call(call) => {
            call.span.source = source;
            for argument in &mut call.arguments {
                rewrite_expr(argument, prefix, names, source);
            }
        }
        LinearGradient { stops, .. } | RadialGradient { stops } => {
            for stop in stops {
                stop.span.source = source;
                rewrite_expr(&mut stop.color, prefix, names, source);
            }
        }
        EnumValue {
            name,
            variant,
            fields,
            ..
        } => {
            if let Some(symbol) = names.get(name) {
                *name = symbol.clone();
            }
            variant.span.source = source;
            for field in fields {
                field.span.source = source;
                rewrite_expr(&mut field.value, prefix, names, source);
            }
        }
        Lambda { body, .. } => rewrite_expr(body, prefix, names, source),
        Match { selector, arms } => {
            rewrite_expr(selector, prefix, names, source);
            for arm in arms {
                rewrite_pattern_spans(&mut arm.pattern, source);
                rewrite_expr(&mut arm.result, prefix, names, source);
            }
        }
        Literal { .. } | Reference(_) | Markdown(_) => {}
    }
}

fn rewrite_pattern_spans(pattern: &mut ast::EnumPattern, source: usize) {
    pattern.variant.span.source = source;
    for field in &mut pattern.fields {
        field.span.source = source;
        field.binding_span.source = source;
    }
}

fn rewrite_global_reference(reference: &mut String, globals: &BTreeMap<String, String>) {
    if let Some((receiver, rest)) = reference.split_once('.')
        && let Some(symbol) = globals.get(receiver)
        && symbol != receiver
    {
        *reference = format!("{receiver}@{symbol}.{rest}");
    }
}

fn rewrite_global_expr(expr: &mut ast::Expr, globals: &BTreeMap<String, String>) {
    use ast::ExprKind::*;
    match &mut expr.kind {
        Reference(reference) => rewrite_global_reference(reference, globals),
        Call(call) => {
            rewrite_global_reference(&mut call.callee, globals);
            for value in &mut call.arguments {
                rewrite_global_expr(value, globals);
            }
        }
        Unary { value, .. } => rewrite_global_expr(value, globals),
        Binary { left, right, .. } => {
            rewrite_global_expr(left, globals);
            rewrite_global_expr(right, globals);
        }
        Conditional { condition, yes, no } => {
            for value in [condition, yes, no] {
                rewrite_global_expr(value, globals);
            }
        }
        Lambda { parameter, body } => {
            let mut locals = globals.clone();
            locals.remove(parameter);
            rewrite_global_expr(body, &locals);
        }
        Match { selector, arms } => {
            rewrite_global_expr(selector, globals);
            for arm in arms {
                let locals = globals_without_pattern(globals, &arm.pattern);
                rewrite_global_expr(&mut arm.result, &locals);
            }
        }
        Array(values) => {
            for value in values {
                rewrite_global_expr(value, globals);
            }
        }
        EnumValue { fields, .. }
        | Record {
            fields, base: None, ..
        } => {
            for field in fields {
                rewrite_global_expr(&mut field.value, globals);
            }
        }
        Record { fields, base, .. } => {
            for field in fields {
                rewrite_global_expr(&mut field.value, globals);
            }
            if let Some(base) = base {
                rewrite_global_expr(base, globals);
            }
        }
        Translation { arguments, .. } => {
            for argument in arguments {
                rewrite_global_expr(&mut argument.value, globals);
            }
        }
        LinearGradient { stops, .. } | RadialGradient { stops } => {
            for stop in stops {
                rewrite_global_expr(&mut stop.color, globals);
            }
        }
        _ => {}
    }
}

fn globals_without_pattern(
    globals: &BTreeMap<String, String>,
    pattern: &ast::EnumPattern,
) -> BTreeMap<String, String> {
    let mut locals = globals.clone();
    for field in &pattern.fields {
        locals.remove(&field.binding);
    }
    locals
}

fn rewrite_global_members(members: &mut [ast::Member], globals: &BTreeMap<String, String>) {
    for member in members {
        match member {
            ast::Member::Property(property) => {
                if let Some(value) = &mut property.value {
                    rewrite_global_expr(value, globals);
                }
            }
            ast::Member::Binding(binding) => rewrite_global_expr(&mut binding.value, globals),
            ast::Member::Callback(callback) => {
                if let Some(alias) = &mut callback.alias {
                    rewrite_global_reference(alias, globals);
                }
            }
            ast::Member::Handler(handler) => {
                let locals = rewrite_global_statements(&mut handler.statements, globals);
                if let Some(value) = &mut handler.result {
                    rewrite_global_expr(value, &locals);
                }
            }
            ast::Member::Element(element) => {
                if let Some(value) = &mut element.condition {
                    rewrite_global_expr(value, globals);
                }
                let local_globals;
                let globals = if let Some(arm) = &mut element.view_match {
                    rewrite_global_expr(&mut arm.selector, globals);
                    local_globals = globals_without_pattern(globals, &arm.pattern);
                    if let Some(guard) = &mut arm.guard {
                        rewrite_global_expr(guard, &local_globals);
                    }
                    &local_globals
                } else {
                    globals
                };
                if let Some(repeat) = &mut element.repeat {
                    rewrite_global_expr(&mut repeat.model, globals);
                }
                rewrite_global_members(&mut element.members, globals);
            }
            ast::Member::Animation(animation) => {
                for option in &mut animation.options {
                    if let ast::AnimationValue::Expression(value) = &mut option.value {
                        rewrite_global_expr(value, globals);
                    }
                }
            }
            ast::Member::States(states) => {
                for state in &mut states.states {
                    if let Some(value) = &mut state.when {
                        rewrite_global_expr(value, globals);
                    }
                    for change in &mut state.changes {
                        rewrite_global_expr(&mut change.value, globals);
                    }
                    for animation in state
                        .transitions
                        .iter_mut()
                        .flat_map(|transition| &mut transition.animations)
                    {
                        for option in &mut animation.options {
                            if let ast::AnimationValue::Expression(value) = &mut option.value {
                                rewrite_global_expr(value, globals);
                            }
                        }
                    }
                }
            }
            ast::Member::Children(_) | ast::Member::SlotMarker { .. } => {}
            ast::Member::SlotFill { members, .. } => rewrite_global_members(members, globals),
        }
    }
}

fn rewrite_global_statements(
    statements: &mut [ast::Statement],
    globals: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut globals = globals.clone();
    for statement in statements {
        let names = &globals;
        match statement {
            ast::Statement::Match { selector, arms, .. } => {
                rewrite_global_expr(selector, names);
                for (pattern, body) in arms {
                    rewrite_global_statements(body, &globals_without_pattern(names, pattern));
                }
            }
            ast::Statement::Jump { value, .. } => {
                if let Some(value) = value {
                    rewrite_global_expr(value, names);
                }
            }
            ast::Statement::Let { local, value, .. } => {
                rewrite_global_expr(value, names);
                globals.remove(local);
            }
            ast::Statement::Assignment(assignment) => {
                rewrite_global_reference(&mut assignment.target, names);
                rewrite_global_expr(&mut assignment.value, names);
            }
            ast::Statement::Call(call) => {
                rewrite_global_reference(&mut call.callee, names);
                for value in &mut call.arguments {
                    rewrite_global_expr(value, names);
                }
            }
            ast::Statement::If {
                condition,
                then_body,
                else_body,
                ..
            } => {
                rewrite_global_expr(condition, names);
                rewrite_global_statements(then_body, names);
                rewrite_global_statements(else_body, names);
            }
            ast::Statement::For {
                iteration, body, ..
            } => {
                rewrite_global_expr(&mut iteration.model, names);
                let mut local_globals = names.clone();
                local_globals.remove(&iteration.item);
                if let Some(index) = &iteration.index {
                    local_globals.remove(index);
                }
                rewrite_global_statements(body, &local_globals);
            }
        }
    }
    globals
}
