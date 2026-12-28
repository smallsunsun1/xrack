use crate::{Failure, Operation, Workspace};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use xrack_ir::modules::{ModuleError, resolve_indexed_document};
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
const MAX_TOTAL: usize = 32 << 20;
const MAX_FILES: usize = 512;
const MAX_ERRORS: usize = 32;

struct Source {
    path: String,
    text: String,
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

#[derive(Default)]
struct Snapshot {
    sources: BTreeMap<PathBuf, Source>,
    parsed: BTreeMap<PathBuf, Document>,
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

    // Only visit explicit local XR imports. Missing or undeclared inputs must never
    // trigger SDK search paths, Cargo project discovery or access to a parent tree.
    fn collect(&mut self, workspace: &Workspace, entry: &Path) -> Result<(), Failure> {
        let mut todo = vec![entry.to_owned()];
        while let Some(file) = todo.pop() {
            if self.sources.contains_key(&file) {
                continue;
            }
            if self.sources.len() >= MAX_FILES {
                return Err(Failure::invalid("Too many source files"));
            }
            let mut text = String::new();
            File::open(&file)
                .map_err(Failure::io)?
                .take(MAX_FILE + 1)
                .read_to_string(&mut text)
                .map_err(Failure::io)?;
            self.size += text.len();
            if text.len() as u64 > MAX_FILE || self.size > MAX_TOTAL {
                return Err(Failure::invalid("Source size limit exceeded"));
            }
            let lines = std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect();
            let parsed = xrack_parser::parse(&text);
            self.sources.insert(
                file.clone(),
                Source {
                    path: workspace.relative(&file)?,
                    text,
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
                match workspace.source(folder, &path) {
                    Ok(dep) => todo.push(dep),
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
        let parsed = self.parsed.iter().map(|(p, d)| (p.clone(), d)).collect();
        let mut files = Vec::new();
        let resolved =
            resolve_indexed_document(main, entry, &parsed, &mut BTreeMap::new(), &mut files);
        let doc = match resolved {
            Ok(doc) => doc,
            Err(ModuleError::Io { source, .. }) => return Err(Failure::io(source)),
            Err(ModuleError::Diagnostics {
                filename,
                diagnostics,
                syntax,
            }) => {
                let file = Path::new(&filename).canonicalize().map_err(Failure::io)?;
                if !self.sources.contains_key(&file) {
                    return Err(Failure::denied());
                }
                for error in diagnostics {
                    self.report(&file, error, if syntax { "syntax" } else { "semantic" });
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
        hash.update(Sha256::digest(item.text.as_bytes()));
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
            let tokens = scan(&source.text);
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
                let range = declaration_range(&tokens, start, name).unwrap_or(start..start);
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
