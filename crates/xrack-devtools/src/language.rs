use crate::{Failure, Operation, Workspace};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use xrack_ir::modules::{
    ModuleError, ResolvedImports, parse_import_map, resolve_snapshot_document,
};
use xrack_syntax::{
    ast::{Diagnostic, Document, Span},
    builtins::ItemKind,
    editor_tokens::{declaration_range, scan, usage_range},
    item_schema::EventParameters,
    source::{byte_offset, diagnostic_width},
};

pub(crate) fn component_names() -> &'static [&'static str] {
    // The resolved schema also has internal delegates that cannot be named
    // as components in source. Only advertise the public built-in vocabulary.
    static NAMES: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(|| {
        let mut names: Vec<_> = ItemKind::BUILTINS.iter().map(|kind| kind.name()).collect();
        names.sort_unstable();
        names
    });
    &NAMES
}

pub(crate) fn components(args: &Value) -> Value {
    let query = args["query"].as_str().unwrap_or("").to_ascii_lowercase();
    let names = component_names()
        .iter()
        .filter(|name| name.to_ascii_lowercase().contains(&query))
        .map(|name| json!({"component":name}))
        .collect();
    page(names, args)
}

pub fn component(name: &str, member: Option<&str>) -> Result<Value, Failure> {
    let decl = ItemKind::from_builtin_name(name)
        .and_then(xrack_ir::builtin_schema::get)
        .ok_or_else(|| {
            Failure::new("COMPONENT_NOT_FOUND", "Unknown built-in XRack component", 3)
        })?;
    let properties: BTreeMap<_, _> = decl
        .properties
        .iter()
        .filter(|p| member.is_none_or(|m| m == p.name()))
        .map(|p| {
            (
                p.name(),
                json!({
                    "type": p.type_label(None),
                    "bindable": p.access.bindable,
                    "readable": p.access.readable.is_some(),
                    "twoWay": p.access.two_way,
                    "animatable": p.access.animatable,
                }),
            )
        })
        .collect();
    let events: Vec<_> = decl
        .events
        .iter()
        .filter(|e| member.is_none_or(|m| m == e.name))
        .map(|e| match e.parameters {
            EventParameters::Fixed(types) => json!({"name":e.name,"signature":e.signature(types)}),
            EventParameters::ChoiceValue => json!({"name":e.name,"parameters":"choiceValue"}),
            EventParameters::SceneDelegate => json!({"name":e.name,"parameters":"sceneDelegate"}),
        })
        .collect();
    let methods: Vec<_> = decl
        .methods
        .iter()
        .filter(|method| member.is_none_or(|m| m == method.signature.name))
        .map(|m| {
            json!({
                "signature": m.signature.signature(),
                "documentation": m.signature.documentation,
                "handlerOnly": m.handler_only,
                "inherited": m.inherited,
            })
        })
        .collect();
    if member.is_some() && methods.is_empty() && events.is_empty() && properties.is_empty() {
        return Err(Failure::new(
            "MEMBER_NOT_FOUND",
            "Unknown member on this built-in component",
            3,
        ));
    }
    Ok(
        json!({"component":decl.kind.name(),"properties":properties,"events":events,"methods":methods}),
    )
}

const MAX_FILE: u64 = 8 << 20;
const MAX_IMPORT_MAP: u64 = 256 << 10;
const MAX_TOTAL: usize = 32 << 20;
const MAX_FILES: usize = 512;
const MAX_ERRORS: usize = 32;
const MAX_CACHED_INPUT: usize = 2 << 20;

// Retain at most one small import graph per MCP workspace. Only immutable
// parser output is reusable. Paths, bytes, import edges and semantic results
// must be established again for every operation, including a cache hit.
struct ParsedFile {
    digest: [u8; 32],
    document: Arc<Document>,
}

#[derive(Default)]
pub(crate) struct ParseCache(Mutex<BTreeMap<PathBuf, ParsedFile>>);

impl ParseCache {
    fn lookup(&self, path: &Path, digest: &[u8; 32]) -> Option<Arc<Document>> {
        let entries = self.0.lock().ok()?;
        let cached = entries.get(path)?;
        (&cached.digest == digest).then(|| Arc::clone(&cached.document))
    }

    fn replace(&self, view: &Snapshot) {
        let mut entries = BTreeMap::new();
        if view.size <= MAX_CACHED_INPUT {
            for (path, doc) in &view.parsed {
                entries.insert(
                    path.clone(),
                    ParsedFile {
                        digest: view.sources[path].digest,
                        document: Arc::clone(doc),
                    },
                );
            }
        }
        if let Ok(mut previous) = self.0.lock() {
            std::mem::swap(&mut *previous, &mut entries);
        }
    }
}

struct Source {
    path: String,
    text: String,
    digest: [u8; 32],
    lines: Vec<usize>,
}
impl Source {
    fn range(&self, start: usize, end: usize) -> Value {
        let position = |at: usize| {
            let line = self.lines.partition_point(|&i| i <= at) - 1;
            let character = self.text[self.lines[line]..at]
                .trim_end_matches('\r')
                .encode_utf16()
                .count();
            json!({"line":line,"character":character})
        };
        json!({"start":position(start),"end":position(end)})
    }
    fn location(&self, r: &std::ops::Range<usize>) -> Value {
        json!({"path":self.path,"range":self.range(r.start,r.end),"name":self.text[r.clone()]})
    }
    fn cursor(&self, line: usize, column: usize) -> Result<usize, Failure> {
        let start = *self
            .lines
            .get(line)
            .ok_or_else(|| Failure::invalid("Line outside source"))?;
        let end = self.lines.get(line + 1).copied().unwrap_or(self.text.len());
        let text = self.text[start..end].trim_end_matches(['\r', '\n']);
        let mut chars = 0;
        for (at, ch) in text.char_indices() {
            if chars == column {
                return Ok(start + at);
            }
            chars += ch.len_utf16();
        }
        if chars == column {
            return Ok(start + text.len());
        }
        Err(Failure::invalid(
            "Expected a valid UTF-16 character boundary",
        ))
    }
    fn diagnostic(&self, issue: Diagnostic, phase: &str, severity: &str) -> Value {
        let start = byte_offset(&self.text, &self.lines, issue.span);
        let end = start + diagnostic_width(&self.text[start..], phase == "semantic");
        json!({"severity":severity,"code":phase,"path":self.path,
            "range":self.range(start,end),
            "message":issue.message.chars().take(1024).collect::<String>()})
    }
}

struct ImportMap {
    path: String,
    digest: [u8; 32],
    targets: BTreeMap<String, PathBuf>,
}

#[derive(Default)]
struct Snapshot {
    sources: BTreeMap<PathBuf, Source>,
    parsed: BTreeMap<PathBuf, Arc<Document>>,
    imports: ResolvedImports,
    maps: BTreeMap<PathBuf, Option<ImportMap>>,
    input_count: usize,
    size: usize,
    diagnostics: Vec<Value>,
    errors: usize,
    warnings: usize,
}
impl Snapshot {
    fn report(&mut self, path: &Path, issue: Diagnostic, phase: &str) {
        let severity = if phase == "redundant-anchor-size" {
            self.warnings += 1;
            "warning"
        } else {
            self.errors += 1;
            "error"
        };
        if self.diagnostics.len() < MAX_ERRORS {
            self.diagnostics
                .push(self.sources[path].diagnostic(issue, phase, severity));
        }
    }

    fn read_input(&mut self, path: &Path, limit: u64) -> Result<String, Failure> {
        if self.input_count >= MAX_FILES {
            return Err(Failure::invalid("Too many source files"));
        }
        if !path.is_file() {
            return Err(Failure::denied());
        }
        let mut text = String::new();
        File::open(path)
            .map_err(Failure::io)?
            .take(limit + 1)
            .read_to_string(&mut text)
            .map_err(Failure::io)?;
        self.input_count += 1;
        self.size += text.len();
        if text.len() as u64 > limit || self.size > MAX_TOTAL {
            return Err(Failure::invalid("Source size limit exceeded"));
        }
        Ok(text)
    }

    // A file beside the importing module wins. Only a missing bare name
    // allows the explicit map in that same directory to participate.
    fn dependency(
        &mut self,
        workspace: &Workspace,
        folder: &Path,
        name: &str,
    ) -> Result<PathBuf, Failure> {
        let missing = match workspace.source(folder, name) {
            Err(err) if err.code == "NOT_FOUND" && !name.contains('/') => err,
            other => return other,
        };
        if !self.maps.contains_key(folder) {
            let mapping = match workspace.resolve(folder, xrack_ir::modules::IMPORT_MAP_FILE) {
                Ok(path) => {
                    let bytes = self.read_input(&path, MAX_IMPORT_MAP)?;
                    let path = workspace.relative(&path)?;
                    let targets = parse_import_map(bytes.as_bytes()).map_err(|err| {
                        Failure::new("INVALID_SOURCE", format!("{path}: {err}"), 3)
                    })?;
                    Some(ImportMap {
                        path,
                        digest: Sha256::digest(bytes.as_bytes()).into(),
                        targets,
                    })
                }
                Err(err) if err.code == "NOT_FOUND" => None,
                Err(err) => return Err(err),
            };
            self.maps.insert(folder.to_owned(), mapping);
        }
        let target = self.maps[folder]
            .as_ref()
            .and_then(|map| map.targets.get(name))
            .ok_or(missing)?;
        workspace.source(folder, target.to_str().ok_or_else(Failure::denied)?)
    }

    // Only visit explicit local XR imports. Missing or undeclared inputs must never
    // trigger SDK search paths, Cargo project discovery or access to a parent tree.
    fn collect(&mut self, workspace: &Workspace, entry: &Path) -> Result<(), Failure> {
        let mut todo = vec![entry.to_owned()];
        while let Some(file) = todo.pop() {
            if self.sources.contains_key(&file) {
                continue;
            }
            let text = self.read_input(&file, MAX_FILE)?;
            let lines = std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect();
            let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
            let cached = workspace
                .parse_cache
                .as_ref()
                .and_then(|c| c.lookup(&file, &digest));
            let parsed = cached.map_or_else(|| xrack_parser::parse(&text).map(Arc::new), Ok);
            self.sources.insert(
                file.clone(),
                Source {
                    path: workspace.relative(&file)?,
                    text,
                    digest,
                    lines,
                },
            );
            let doc = match parsed {
                Ok(doc) => doc,
                Err(errors) => {
                    for error in errors {
                        self.report(&file, error, "syntax");
                    }
                    continue;
                }
            };
            let folder = file.parent().ok_or_else(Failure::denied)?;
            for import in &doc.imports {
                let path: String = serde_json::from_str(&import.path)
                    .map_err(|_| Failure::invalid("Invalid import path"))?;
                if !path.ends_with(".xr") {
                    self.report(
                        &file,
                        Diagnostic {
                            span: import.span,
                            message: format!("Only local .xr imports are supported: {path}"),
                        },
                        "import",
                    );
                    continue;
                }
                match self.dependency(workspace, folder, &path) {
                    Ok(dep) => {
                        self.imports
                            .entry(file.clone())
                            .or_default()
                            .insert(path, dep.clone());
                        todo.push(dep);
                    }
                    Err(e) if e.code == "NOT_FOUND" => self.report(
                        &file,
                        Diagnostic {
                            span: import.span,
                            message: format!("Local import not found: {path}"),
                        },
                        "import",
                    ),
                    Err(e) => return Err(e),
                }
            }
            self.parsed.insert(file, doc);
        }
        if let Some(cache) = &workspace.parse_cache {
            cache.replace(self);
        }
        Ok(())
    }

    fn resolve(&mut self, entry: &Path) -> Result<Option<(Document, Vec<PathBuf>)>, Failure> {
        if self.errors != 0 {
            return Ok(None);
        }
        let main = self
            .parsed
            .remove(entry)
            .ok_or_else(|| Failure::invalid("Missing entry source"))?;
        let main = Arc::unwrap_or_clone(main);
        let parsed = self
            .parsed
            .iter()
            .map(|(p, d)| (p.clone(), d.as_ref()))
            .collect();
        let mut files = Vec::new();
        let resolved = resolve_snapshot_document(main, entry, &parsed, &self.imports, &mut files);
        let doc = match resolved {
            Ok(doc) => doc,
            Err(ModuleError::Io { source, .. }) => return Err(Failure::io(source)),
            Err(ModuleError::Diagnostics {
                filename,
                diagnostics,
                syntax,
            }) => {
                let file = Path::new(&filename);
                if !self.sources.contains_key(file) {
                    return Err(Failure::denied());
                }
                for error in diagnostics {
                    self.report(file, error, if syntax { "syntax" } else { "semantic" });
                }
                return Ok(None);
            }
        };
        Ok(Some((doc, files)))
    }

    fn analyze(&mut self, entry: &Path) -> Result<(), Failure> {
        let Some((doc, files)) = self.resolve(entry)? else {
            return Ok(());
        };
        let doc = xrack_ir::declare_handles(&doc);
        let path_for = |span: Span| {
            span.source
                .checked_sub(1)
                .and_then(|i| files.get(i))
                .map_or(entry, PathBuf::as_path)
        };
        match xrack_ir::semantic::for_each_component(&doc, |_, _| {}) {
            Ok(()) => {
                for warning in xrack_ir::semantic::anchor_size_warnings(&doc) {
                    self.report(path_for(warning.span), warning, "redundant-anchor-size");
                }
            }
            Err(errors) => {
                for error in errors {
                    self.report(path_for(error.span), error, "semantic");
                }
            }
        }
        Ok(())
    }
}

pub fn analyze(
    workspace: &Workspace,
    op: Operation,
    args: &Value,
    name: &str,
    source: &mut Value,
) -> Result<Value, Failure> {
    // Parsing and lowering a large UI can exceed the Windows main thread's stack.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("xrack-check".into())
            .stack_size(32 << 20)
            .spawn_scoped(scope, move || check_disk(workspace, op, args, name, source))
            .map_err(Failure::io)?
            .join()
            .map_err(|_| Failure::new("HOST_FAILED", "Language check worker failed", 7))?
    })
}

fn check_disk(
    workspace: &Workspace,
    op: Operation,
    args: &Value,
    name: &str,
    source: &mut Value,
) -> Result<Value, Failure> {
    #[cfg(windows)]
    let normalized = name.replace('\\', "/");
    #[cfg(windows)]
    let name = normalized.as_str();
    let entry = workspace.source(&workspace.root, name)?;
    let mut view = Snapshot::default();
    view.collect(workspace, &entry)?;
    let mut hash = Sha256::new();
    hash.update(b"xrack.language.check@1\0");
    hash.update(workspace.relative(&entry)?.as_bytes());
    hash.update([0]);
    for item in view.sources.values() {
        hash.update(item.path.as_bytes());
        hash.update([0]);
        hash.update(item.digest);
    }
    for map in view.maps.values().flatten() {
        hash.update(map.path.as_bytes());
        hash.update([0]);
        hash.update(map.digest);
    }
    source["snapshotId"] = json!(crate::workspace::digest_id(&hash.finalize()));
    if args
        .get("snapshotId")
        .is_some_and(|id| id != &source["snapshotId"])
    {
        return Err(Failure::new(
            "CURSOR_STALE",
            "Saved source files changed",
            5,
        ));
    }
    if op == Operation::Symbols {
        return Ok(view.symbols(args));
    }
    if matches!(op, Operation::Definition | Operation::References) {
        let file = if let Some(file) = args["file"].as_str() {
            workspace.source(&workspace.root, file)?
        } else {
            entry.clone()
        };
        return view.lookup(&entry, &file, op, args);
    }
    view.analyze(&entry)?;
    Ok(json!({
        "entry":workspace.relative(&entry)?,
        "checks":["syntax","localImports","semantics","anchorSizes"],
        "passed":view.errors==0,
        "summary":{"errors":view.errors,"warnings":view.warnings,"files":view.sources.len()},
        "truncated":view.errors+view.warnings>view.diagnostics.len(),
        "diagnostics":view.diagnostics
    }))
}

fn page(items: Vec<Value>, args: &Value) -> Value {
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let count = items.len();
    let limit = args["limit"].as_u64().unwrap_or(32) as usize;
    let end = offset.saturating_add(limit);
    json!({"count":count,"items":items.into_iter().skip(offset).take(limit).collect::<Vec<_>>(),
        "nextOffset":(end<count).then_some(end)})
}

impl Snapshot {
    fn symbols(&self, args: &Value) -> Value {
        let query = args["query"].as_str().unwrap_or("").to_ascii_lowercase();
        let mut items = Vec::new();
        for (path, doc) in &self.parsed {
            let source = &self.sources[path];
            let tokens = std::cell::OnceCell::new();
            let components = doc.components.iter().map(|c| {
                (
                    &c.name,
                    c.exported,
                    c.span,
                    if c.global { "global" } else { "component" },
                )
            });
            let records = doc
                .records
                .iter()
                .map(|r| (&r.name, r.exported, r.span, "record"));
            for (name, exported, span, kind) in components.chain(records) {
                if !name.to_ascii_lowercase().contains(&query) {
                    continue;
                }
                let start = byte_offset(&source.text, &source.lines, span);
                let range =
                    declaration_range(tokens.get_or_init(|| scan(&source.text)), start, name)
                        .unwrap_or(start..start);
                items.push(
                    json!({"path":source.path,"name":name,"kind":kind,"exported":exported,
                    "range":source.range(range.start,range.end)}),
                );
            }
        }
        let mut result = page(items, args);
        result["incomplete"] = json!(self.errors != 0);
        result
    }

    fn lookup(
        &mut self,
        entry: &Path,
        file: &Path,
        op: Operation,
        args: &Value,
    ) -> Result<Value, Failure> {
        let Some((doc, files)) = self.resolve(entry)? else {
            return Err(Failure::new(
                "INVALID_SOURCE",
                "Run language check and resolve syntax or import errors first",
                3,
            ));
        };
        let source = self
            .sources
            .get(file)
            .ok_or_else(|| Failure::new("NOT_FOUND", "File is not part of this entry", 3))?;
        let at = source.cursor(
            args["line"].as_u64().unwrap_or_default() as usize,
            args["character"].as_u64().unwrap_or_default() as usize,
        )?;
        let uses = xrack_ir::semantic::resolve_symbols(&doc).map_err(|_| {
            Failure::new(
                "INVALID_SOURCE",
                "Run language check and resolve semantic errors first",
                3,
            )
        })?;
        let path_for = |span: Span| {
            span.source
                .checked_sub(1)
                .and_then(|i| files.get(i))
                .map_or(entry, PathBuf::as_path)
        };
        let mut tokens = BTreeMap::new();
        let mut sites = Vec::new();
        let mut found = None;
        for reference in uses {
            if reference.usage.line == 0 || reference.declaration.line == 0 {
                continue;
            }
            let usage = path_for(reference.usage);
            let decl = path_for(reference.declaration);
            let (Some(src), Some(target)) = (self.sources.get(usage), self.sources.get(decl))
            else {
                continue;
            };
            let offset = byte_offset(&src.text, &src.lines, reference.usage);
            let Some(used) = usage_range(
                tokens.entry(usage).or_insert_with(|| scan(&src.text)),
                offset,
                &reference.spelling,
                reference.segment,
            ) else {
                continue;
            };
            let start = byte_offset(&target.text, &target.lines, reference.declaration);
            let Some(declared) = declaration_range(
                tokens.entry(decl).or_insert_with(|| scan(&target.text)),
                start,
                &reference.name,
            ) else {
                continue;
            };
            if (usage == file && used.contains(&at)) || (decl == file && declared.contains(&at)) {
                found = Some((decl, declared.clone()));
                if op == Operation::Definition {
                    break;
                }
            }
            sites.push((decl, declared, usage, used));
        }
        let Some((path, declared)) = found else {
            return Err(Failure::new(
                "NOT_FOUND",
                "No compiler-resolved reference at this position",
                3,
            ));
        };
        let definition = self.sources[path].location(&declared);
        if op == Operation::Definition {
            return Ok(json!({"definition":definition}));
        }
        let mut references: Vec<_> = sites
            .into_iter()
            .filter(|(p, r, _, _)| *p == path && *r == declared)
            .map(|(_, _, u, r)| (u, r))
            .collect();
        references.sort_by_key(|(u, r)| (*u, r.start));
        references.dedup();
        let mut result = page(
            references
                .iter()
                .map(|(u, r)| self.sources[*u].location(r))
                .collect(),
            args,
        );
        result["definition"] = definition;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn collect(ws: &Workspace, entry: &Path) -> Snapshot {
        let mut view = Snapshot::default();
        view.collect(ws, entry).unwrap();
        view
    }

    #[test]
    fn snapshot_resolves_only_the_validated_import_edges() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let entry = root.join("main.xr");
        let leaf = root.join("api.xr");
        let map = root.join("xrack-imports.json");
        fs::write(&entry, r#"import { Meter } from "meter.xr"; export component App inherits Window { Meter {} }"#).unwrap();
        fs::write(&map, r#"{"meter.xr":"api.xr"}"#).unwrap();
        fs::write(&leaf, "export component Meter inherits Rectangle {}").unwrap();
        let ws = Workspace::open(&root).unwrap().for_mcp().unwrap();
        let mut view = collect(&ws, &entry);
        // The live filesystem can change between collection and semantic
        // resolution. The captured paths and buffers still belong together.
        fs::write(&map, "invalid").unwrap();
        fs::write(root.join("meter.xr"), "broken").unwrap();
        fs::remove_file(&leaf).unwrap();
        let (_, files) = view.resolve(&entry).unwrap().unwrap();
        assert!(files.contains(&leaf));
        assert_eq!(view.errors, 0);
        let current = ws.check_source("main.xr", "current");
        assert_ne!(current.exit, 0);
        assert_eq!(current.value["data"]["diagnostics"][0]["path"], "meter.xr");
    }

    #[test]
    fn import_maps_are_local_bounded_and_validated_before_use() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        fs::create_dir(&root).unwrap();
        fs::write(
            dir.path().join("outside.xr"),
            "export component Meter inherits Text {}",
        )
        .unwrap();
        fs::write(
            dir.path().join("xrack-imports.json"),
            r#"{"meter.xr":"outside.xr"}"#,
        )
        .unwrap();
        fs::write(root.join("main.xr"), r#"import { Meter } from "meter.xr"; export component App inherits Window { Meter {} }"#).unwrap();
        let ws = Workspace::open(&root).unwrap().for_mcp().unwrap();
        let check = || ws.check_source("main.xr", "current").value;
        assert_eq!(check()["data"]["diagnostics"][0]["code"], "import");
        let map = root.join("xrack-imports.json");
        fs::write(&map, r#"{"meter.xr":"../outside.xr"}"#).unwrap();
        assert_eq!(check()["error"]["code"], "DENIED");
        for invalid in [
            "{",
            r#"{"meter.xr":"file.txt"}"#,
            r#"{"nested/meter.xr":"api.xr"}"#,
        ] {
            fs::write(&map, invalid).unwrap();
            assert_eq!(check()["error"]["code"], "INVALID_SOURCE");
        }
        fs::write(&map, " ".repeat(MAX_IMPORT_MAP as usize + 1)).unwrap();
        assert_eq!(check()["error"]["code"], "INVALID_ARGUMENT");
        fs::write(
            root.join("meter.xr"),
            "export component Meter inherits Rectangle {}",
        )
        .unwrap();
        assert_eq!(check()["data"]["passed"], true);
    }

    #[cfg(unix)]
    #[test]
    fn a_cached_module_cannot_hide_a_replaced_map_or_target_symlink() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let map = root.join("xrack-imports.json");
        let nested = root.join("ui");
        fs::create_dir(&nested).unwrap();
        fs::write(root.join("main.xr"), r#"import { Meter } from "meter.xr"; export component App inherits Window { Meter {} }"#).unwrap();
        fs::write(&map, r#"{"meter.xr":"ui/api.xr"}"#).unwrap();
        fs::write(
            nested.join("api.xr"),
            "export component Meter inherits Rectangle {}",
        )
        .unwrap();
        let ws = Workspace::open(root).unwrap().for_mcp().unwrap();
        let check = || ws.check_source("main.xr", "test").value;
        assert_eq!(check()["data"]["passed"], true);
        let saved = root.join("original.json");
        fs::rename(&map, &saved).unwrap();
        symlink(&saved, &map).unwrap();
        assert_eq!(check()["error"]["code"], "DENIED");
        fs::remove_file(&map).unwrap();
        fs::rename(&saved, &map).unwrap();
        assert_eq!(check()["data"]["passed"], true);
        let renamed = root.join("renamed");
        fs::rename(&nested, &renamed).unwrap();
        symlink(&renamed, &nested).unwrap();
        assert_eq!(check()["error"]["code"], "DENIED");
    }

    #[test]
    fn mcp_reuses_only_identical_files_in_the_latest_small_import_graph() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let main = root.join("main.xr");
        let child = root.join("leaf.xr");
        let body =
            r#"import { Leaf } from "leaf.xr"; export component App inherits Window { Leaf {} }"#;
        let leaf = "export component Leaf inherits Rectangle {}";
        fs::write(&main, body).unwrap();
        fs::write(&child, leaf).unwrap();
        let cli = Workspace::open(&root).unwrap();
        assert!(cli.parse_cache.is_none());
        let ws = Workspace::open(&root).unwrap().for_mcp().unwrap();
        let first = collect(&ws, &main);
        let warm = collect(&ws, &main);
        assert!(Arc::ptr_eq(&first.parsed[&main], &warm.parsed[&main]));
        assert!(Arc::ptr_eq(&first.parsed[&child], &warm.parsed[&child]));
        let initial = ws.check_source("main.xr", "test");
        assert_eq!(initial.exit, 0);
        assert_eq!(initial.value, cli.check_source("main.xr", "test").value);

        // An editor can change the bytes without changing file size or mtime.
        let stamp = child.metadata().unwrap().modified().unwrap();
        fs::write(&child, leaf.replace("Leaf", "Loaf")).unwrap();
        File::options()
            .write(true)
            .open(&child)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        let changed = collect(&ws, &main);
        assert!(Arc::ptr_eq(&first.parsed[&main], &changed.parsed[&main]));
        assert!(!Arc::ptr_eq(&first.parsed[&child], &changed.parsed[&child]));
        let bad = ws.check_source("main.xr", "test");
        assert_eq!(bad.exit, 1);
        assert_ne!(
            initial.value["source"]["snapshotId"],
            bad.value["source"]["snapshotId"]
        );
        assert_eq!(bad.value, cli.check_source("main.xr", "test").value);
        fs::remove_file(&child).unwrap();
        let missing = ws.check_source("main.xr", "test");
        assert_eq!(missing.value["data"]["diagnostics"][0]["code"], "import");

        let next = root.join("next.xr");
        fs::write(&next, leaf).unwrap();
        fs::write(&main, body.replace("leaf.xr", "next.xr")).unwrap();
        let repaired = ws.check_source("main.xr", "test");
        assert_eq!(repaired.exit, 0);
        assert_eq!(repaired.value, cli.check_source("main.xr", "test").value);
        assert_ne!(
            initial.value["source"]["snapshotId"],
            repaired.value["source"]["snapshotId"]
        );
        let cache = ws.parse_cache.as_ref().unwrap();
        assert!(
            cache
                .lookup(&child, &first.sources[&child].digest)
                .is_none()
        );
        let mut large = collect(&ws, &main);
        assert!(cache.lookup(&next, &large.sources[&next].digest).is_some());
        large.size = MAX_CACHED_INPUT + 1;
        cache.replace(&large);
        assert!(cache.0.lock().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_warm_import_does_not_bypass_path_validation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        fs::create_dir(&root).unwrap();
        let local = root.join("leaf.xr");
        let outside = dir.path().join("same.xr");
        fs::write(
            root.join("main.xr"),
            r#"import { Leaf } from "leaf.xr"; export component App inherits Window { Leaf {} }"#,
        )
        .unwrap();
        fs::write(&local, "export component Leaf inherits Rectangle {}").unwrap();
        let ws = Workspace::open(&root).unwrap().for_mcp().unwrap();
        assert_eq!(ws.check_source("main.xr", "before").exit, 0);
        fs::rename(&local, &outside).unwrap();
        std::os::unix::fs::symlink(&outside, &local).unwrap();
        assert_eq!(
            ws.check_source("main.xr", "after").value["error"]["code"],
            "DENIED"
        );
    }
}
