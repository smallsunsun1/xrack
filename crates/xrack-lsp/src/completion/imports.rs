use crate::analysis::Source;
use crate::completion::{CLASS, ENUM, Index, Member, Role, STRUCT, declared_slots};
use crate::editor_tokens::{self, Token, name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Seek, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
};

pub(super) use xrack_ir::modules::normalize_source_path as normalize;
use xrack_parser::builtins::{
    self, HEIGHTFIELD_EXTENSION, MESH_SOURCE_EXTENSIONS, OBJ_EXTENSION, PhysicsFunction,
};
use xrack_parser::gltf_metadata::{
    INSTANCE_COLOR_ALIAS, INSTANCE_COLOR_ATTRIBUTE, INSTANCE_DATA_ATTRIBUTE,
};

pub(crate) struct Workspace<'a> {
    pub(crate) entry: PathBuf,
    open: BTreeMap<PathBuf, (&'a str, &'a str)>,
    indexed_modules: Option<&'a BTreeMap<PathBuf, Module>>,
    edited_modules: Option<&'a BTreeMap<PathBuf, Module>>,
}

impl<'a> Workspace<'a> {
    pub(crate) fn new(entry: &str, open: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Self> {
        Some(Self {
            entry: file_path(entry)?,
            open: open
                .filter_map(|(uri, text)| Some((normalize(&file_path(uri)?), (uri, text))))
                .collect(),
            indexed_modules: None,
            edited_modules: None,
        })
    }

    pub(crate) fn buffers(&self) -> BTreeMap<PathBuf, &'a str> {
        self.open
            .iter()
            .map(|(path, &(_, text))| (path.clone(), text))
            .collect()
    }

    fn import_source_exists(&self, path: &Path) -> bool {
        self.open.contains_key(&normalize(path)) || path.is_file()
    }

    pub(super) fn module_path(&self, source: &str) -> Option<PathBuf> {
        import_input(&self.entry, source, |path| self.import_source_exists(path))
            .map(|path| normalize(&path))
    }

    pub(super) fn import_targets(&self, tokens: &[Token<'_>]) -> BTreeMap<String, Target> {
        import_targets(&self.entry, tokens, |path| self.import_source_exists(path))
    }

    pub(super) fn indexed(entry: &Path, modules: &'a BTreeMap<PathBuf, Module>) -> Self {
        Self {
            entry: entry.to_owned(),
            open: BTreeMap::new(),
            indexed_modules: Some(modules),
            edited_modules: None,
        }
    }

    pub(super) fn with_edits(mut self, modules: &'a BTreeMap<PathBuf, Module>) -> Self {
        self.edited_modules = Some(modules);
        self
    }

    pub(super) fn for_entry(&self, path: &Path) -> Self {
        Self {
            entry: path.to_owned(),
            open: self.open.clone(),
            indexed_modules: self.indexed_modules,
            edited_modules: self.edited_modules,
        }
    }

    pub(super) fn imported_members(
        &self,
        tokens: &[Token<'_>],
        record: Option<&str>,
    ) -> (
        BTreeMap<String, Vec<Member>>,
        BTreeSet<String>,
        BTreeMap<String, builtins::ItemKind>,
        Option<Vec<Member>>,
    ) {
        let imports = self.import_targets(tokens);
        let mut modules = BTreeMap::new();
        let (members, bases, globals) = self.interfaces(&imports, &mut modules);
        let fields = record.and_then(|alias| {
            let target = imports.get(alias)?;
            let module = self.module(&target.file, &mut modules);
            let declaration = module.records.get(&target.name)?;
            declaration.exported.then(|| declaration.fields.clone())
        });
        (members, globals, bases, fields)
    }

    pub(super) fn interfaces(
        &self,
        imports: &BTreeMap<String, Target>,
        modules: &mut BTreeMap<PathBuf, Module>,
    ) -> (
        BTreeMap<String, Vec<Member>>,
        BTreeMap<String, builtins::ItemKind>,
        BTreeSet<String>,
    ) {
        let mut bases = BTreeMap::new();
        let mut globals = BTreeSet::new();
        let interfaces = imports
            .iter()
            .filter_map(|(alias, target)| {
                let (members, root, global) = self.interface(target.clone(), modules)?;
                if let Some(root) = root {
                    bases.insert(alias.clone(), root);
                }
                if global {
                    globals.insert(alias.clone());
                }
                Some((alias.clone(), members))
            })
            .collect();
        (interfaces, bases, globals)
    }

    pub(super) fn import_symbols(
        &self,
        tokens: &[Token<'_>],
        cursor: usize,
    ) -> Option<Vec<(String, u32)>> {
        let code: Vec<_> = tokens.iter().filter(|t| t.code() || t.quoted()).collect();
        let clause = named_imports(&code)
            .find(|clause| clause.body.start <= cursor && cursor <= clause.body.end)?;
        let before = &clause.names[..clause.names.partition_point(|t| t.range.end <= cursor)];
        let active = before.iter().filter(|t| t.text == ",").count();
        let used: BTreeSet<_> = clause
            .names
            .split(|t| t.text == ",")
            .enumerate()
            .filter_map(|(i, binding)| (i != active).then_some(binding.first()?.text))
            .collect();
        if before
            .iter()
            .rev()
            .take_while(|t| t.text != ",")
            .any(|t| t.text == "as" || t.range.end < cursor)
        {
            return Some(vec![]);
        }
        let file = self.module_path(clause.source.text);
        let module = file.and_then(|file| {
            self.load(&normalize(&file))
                .map(|text| Module::new(&file, &text))
        });
        Some(module.map_or_else(Vec::new, |module| {
            module
                .symbols()
                .filter(|(name, _, _, exported)| *exported && !used.contains(*name))
                .map(|(name, kind, _, _)| (name.to_owned(), kind))
                .collect()
        }))
    }

    pub(super) fn imported_enum(&self, tokens: &[Token<'_>], alias: &str) -> Option<Vec<String>> {
        let imports = self.import_targets(tokens);
        let target = imports.get(alias)?;
        let mut modules = BTreeMap::new();
        let module = self.module(&target.file, &mut modules);
        let declaration = module.enums.get(&target.name)?;
        declaration.exported.then(|| {
            declaration
                .variants
                .iter()
                .map(|(name, _)| name.clone())
                .collect()
        })
    }

    pub(super) fn imported_slots(&self, tokens: &[Token<'_>], alias: &str) -> BTreeSet<String> {
        let mut slots = BTreeSet::new();
        if let Some(target) = self.import_targets(tokens).remove(alias) {
            self.visit_interface(target, &mut BTreeMap::new(), |component| {
                slots.extend(component.slots.iter().cloned());
            });
        }
        slots
    }

    pub(super) fn record_fields<'m>(
        &'m self,
        record: &str,
        file: Option<&Path>,
        imports: &BTreeMap<String, Target>,
        modules: &'m mut BTreeMap<PathBuf, Module>,
    ) -> Option<&'m [Member]> {
        let (path, name, require_export) = if let Some(file) = file {
            let module = self.module(file, modules);
            if module.records.contains_key(record) {
                (file.to_owned(), record.to_owned(), false)
            } else {
                let target = module.imports.get(record)?;
                (target.file.clone(), target.name.clone(), true)
            }
        } else {
            let target = imports.get(record)?;
            (target.file.clone(), target.name.clone(), true)
        };
        let declaration = self.module(&path, modules).records.get(&name)?;
        (!require_export || declaration.exported).then_some(declaration.fields.as_slice())
    }

    pub(crate) fn load(&self, path: &Path) -> Option<Cow<'_, str>> {
        if let Some(&(_, text)) = self.open.get(path) {
            return Some(Cow::Borrowed(text));
        }
        fs::read_to_string(path).ok().map(Cow::Owned)
    }

    pub(crate) fn load_effect_shader(&self, path: &Path) -> Result<Cow<'_, str>, String> {
        if let Some(&(_, text)) = self.open.get(path) {
            return Ok(Cow::Borrowed(text));
        }
        xrack_assets::scene_effect::load_source(path, "shader effect").map(Cow::Owned)
    }

    pub(crate) fn uri(&self, path: &Path) -> Option<String> {
        if let Some(&(uri, _)) = self.open.get(path) {
            return Some(uri.into());
        }
        let path = path.to_str()?;
        #[cfg(windows)]
        let path = if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            unc.replace('\\', "/")
        } else if let Some(unc) = path
            .strip_prefix(r"\\")
            .filter(|path| !path.starts_with("?\\"))
        {
            unc.replace('\\', "/")
        } else {
            format!(
                "/{}",
                path.strip_prefix(r"\\?\")
                    .unwrap_or(path)
                    .replace('\\', "/")
            )
        };
        let mut uri = String::from("file://");
        for byte in path.bytes() {
            if byte.is_ascii_alphanumeric() || b"/:-._~".contains(&byte) {
                uri.push(char::from(byte));
            } else {
                use std::fmt::Write;
                write!(uri, "%{byte:02X}").ok()?;
            }
        }
        Some(uri)
    }

    pub(super) fn module<'m>(
        &'m self,
        path: &Path,
        modules: &'m mut BTreeMap<PathBuf, Module>,
    ) -> &'m Module {
        if let Some(module) = self.edited_modules.and_then(|modules| modules.get(path)) {
            return module;
        }
        if let Some(indexed) = self.indexed_modules {
            if let Some(module) = indexed.get(path) {
                return module;
            }
            return modules.entry(path.to_owned()).or_default();
        }
        let canonical = normalize(path);
        modules.entry(canonical.clone()).or_insert_with(|| {
            self.load(&canonical)
                .map_or_else(Module::default, |text| Module::new(path, &text))
        })
    }

    fn interface(
        &self,
        target: Target,
        modules: &mut BTreeMap<PathBuf, Module>,
    ) -> Option<(Vec<Member>, Option<builtins::ItemKind>, bool)> {
        let mut members = Vec::new();
        let (root, global) = self.visit_interface(target, modules, |component| {
            members.extend(
                component
                    .members
                    .iter()
                    .filter(|member| member.visibility != "private")
                    .cloned(),
            );
        })?;
        Some((members, root, global))
    }

    fn visit_interface(
        &self,
        mut target: Target,
        modules: &mut BTreeMap<PathBuf, Module>,
        mut visit: impl FnMut(&Component),
    ) -> Option<(Option<builtins::ItemKind>, bool)> {
        let mut root = None;
        let mut visited = BTreeSet::new();
        let mut exported = true;
        let mut resolved = false;
        let mut global = false;
        loop {
            let canonical = normalize(&target.file);
            if !visited.insert((canonical.clone(), target.name.clone())) {
                break;
            }
            let module = self.module(&target.file, modules);
            let Some(component) = module.components.get(&target.name) else {
                break;
            };
            if exported && !component.exported {
                break;
            }
            if !resolved {
                global = component.base == "global";
            }
            resolved = true;
            visit(component);
            if module.components.contains_key(&component.base) {
                target.name.clone_from(&component.base);
                exported = false;
            } else if let Some(import) = module.imports.get(&component.base) {
                target = import.clone();
                exported = true;
            } else {
                root = builtins::ItemKind::from_name(&component.base);
                break;
            }
        }
        resolved.then_some((root, global))
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct Target {
    pub(super) file: PathBuf,
    pub(super) input: PathBuf,
    pub(super) name: String,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Module {
    pub(super) components: BTreeMap<String, Component>,
    pub(super) records: BTreeMap<String, Record>,
    pub(super) enums: BTreeMap<String, Enum>,
    pub(super) imports: BTreeMap<String, Target>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Component {
    base: String,
    pub(super) exported: bool,
    pub(super) range: Range<usize>,
    members: Vec<Member>,
    slots: BTreeSet<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Record {
    pub(super) exported: bool,
    pub(super) range: Range<usize>,
    pub(super) fields: Vec<Member>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Enum {
    pub(super) exported: bool,
    pub(super) range: Range<usize>,
    pub(super) variants: Vec<(String, Range<usize>)>,
}

pub(super) fn enum_members<'a>(code: &[&'a Token<'a>]) -> Vec<&'a Token<'a>> {
    let mut variants = Vec::new();
    let mut depth = 0_usize;
    let mut next_variant = true;
    for token in code {
        match token.text {
            "}" if depth == 0 => break,
            "(" | "{" => depth += 1,
            ")" | "}" => depth = depth.saturating_sub(1),
            "," if depth == 0 => next_variant = true,
            variant if depth == 0 && next_variant && name(variant) => {
                variants.push(*token);
                next_variant = false;
            }
            _ => {}
        }
    }
    variants
}

impl Module {
    pub(super) fn symbols(&self) -> impl Iterator<Item = (&str, u32, &Range<usize>, bool)> {
        self.components
            .iter()
            .map(|(name, item)| (name.as_str(), CLASS, &item.range, item.exported))
            .chain(
                self.records
                    .iter()
                    .filter(|(name, _)| !self.enums.contains_key(*name))
                    .map(|(name, item)| (name.as_str(), STRUCT, &item.range, item.exported)),
            )
            .chain(
                self.enums
                    .iter()
                    .map(|(name, item)| (name.as_str(), ENUM, &item.range, item.exported)),
            )
    }

    pub(super) fn new(path: &Path, text: &str) -> Self {
        Self::from_tokens(path, &editor_tokens::scan(text), text.len())
    }

    pub(super) fn from_tokens(path: &Path, tokens: &[Token<'_>], end: usize) -> Self {
        let code: Vec<_> = tokens.iter().filter(|t| t.code()).collect();
        let enums = code
            .windows(3)
            .enumerate()
            .filter(|(_, head)| head[0].text == "enum" && name(head[1].text) && head[2].text == "{")
            .map(|(index, head)| {
                let exported = index
                    .checked_sub(1)
                    .is_some_and(|previous| code[previous].text == "export");
                let variants = enum_members(&code[index + 3..])
                    .into_iter()
                    .map(|token| (token.text.to_owned(), token.range.clone()))
                    .collect();
                (
                    head[1].text.into(),
                    Enum {
                        exported,
                        range: head[1].range.clone(),
                        variants,
                    },
                )
            })
            .collect();
        let index = Index::new(&code, end);
        let mut components = BTreeMap::new();
        let mut records = BTreeMap::new();
        let canonical = normalize(path);
        for mut scope in index.scopes {
            if !matches!(scope.role, Role::Record { .. } | Role::Component { .. }) {
                continue;
            }
            let header = &code[scope.header];
            let Some(declaration) =
                header.get(if header.first().is_some_and(|t| t.text == "export") {
                    2
                } else {
                    1
                })
            else {
                continue;
            };
            for member in &mut scope.members {
                member.file = Some(canonical.clone());
                member.type_file.clone_from(&member.file);
            }
            let range = declaration.range.clone();
            match scope.role {
                Role::Record { name, exported } => {
                    records.insert(
                        name.into(),
                        Record {
                            exported,
                            range,
                            fields: scope.members,
                        },
                    );
                }
                Role::Component {
                    name,
                    base,
                    exported,
                } => {
                    components.insert(
                        name.into(),
                        Component {
                            base: base.into(),
                            exported,
                            range,
                            slots: declared_slots(&code, scope.body..scope.close),
                            members: scope.members,
                        },
                    );
                }
                _ => {}
            }
        }
        Self {
            components,
            records,
            enums,
            imports: import_targets(path, tokens, Path::is_file),
        }
    }
}

fn import_targets(
    path: &Path,
    tokens: &[Token<'_>],
    available: impl Fn(&Path) -> bool,
) -> BTreeMap<String, Target> {
    let code: Vec<_> = tokens.iter().filter(|t| t.code() || t.quoted()).collect();
    let mut imports = BTreeMap::new();
    for clause in named_imports(&code) {
        let Some(input) = import_input(path, clause.source.text, &available) else {
            continue;
        };
        let file = normalize(&input);
        for binding in clause.names.split(|t| t.text == ",") {
            let (original, alias) = match binding {
                [original] => (original.text, original.text),
                [original, as_token, alias] if as_token.text == "as" => (original.text, alias.text),
                _ => continue,
            };
            if name(original) && name(alias) {
                imports.entry(alias.into()).or_insert_with(|| Target {
                    file: file.clone(),
                    input: input.clone(),
                    name: original.into(),
                });
            }
        }
    }
    imports
}

pub(super) struct ImportClause<'a, 'source> {
    body: Range<usize>,
    pub(super) names: &'a [&'a Token<'source>],
    pub(super) source: &'a Token<'source>,
}

enum Preamble<'a, 'source> {
    Named(ImportClause<'a, 'source>),
    Font(&'a Token<'source>),
    Translations,
}

fn preamble<'a, 'source>(
    code: &'a [&'a Token<'source>],
) -> impl Iterator<Item = Preamble<'a, 'source>> {
    let mut rest = code;
    std::iter::from_fn(move || {
        let [keyword, open, tail @ ..] = rest else {
            return None;
        };
        if matches!(keyword.text, "import" | "translations")
            && open.quoted()
            && tail.first().is_some_and(|token| token.text == ";")
        {
            rest = &tail[1..];
            return Some(if keyword.text == "import" {
                Preamble::Font(open)
            } else {
                Preamble::Translations
            });
        }
        if keyword.text != "import" || open.text != "{" {
            return None;
        }
        let close = tail.iter().position(|token| token.text == "}")?;
        let [from, source, next @ ..] = &tail[close + 1..] else {
            return None;
        };
        if from.text != "from" || !source.text.starts_with('"') {
            return None;
        }
        rest = if next.first().is_some_and(|token| token.text == ";") {
            &next[1..]
        } else {
            &[]
        };
        Some(Preamble::Named(ImportClause {
            body: open.range.end..tail[close].range.start,
            names: &tail[..close],
            source,
        }))
    })
}

pub(super) fn named_imports<'a, 'source>(
    code: &'a [&'a Token<'source>],
) -> impl Iterator<Item = ImportClause<'a, 'source>> {
    preamble(code).filter_map(|item| match item {
        Preamble::Named(clause) => Some(clause),
        _ => None,
    })
}

pub(super) fn module_import_at<'a, 'source>(
    tokens: &'a [Token<'source>],
    cursor: usize,
) -> Option<&'a Token<'source>> {
    let current = tokens
        .partition_point(|token| token.range.start < cursor)
        .checked_sub(1)?;
    let active = &tokens[current];
    if !active.text.starts_with('"') || !active.blocks_completion(cursor) {
        return None;
    }
    let code: Vec<_> = tokens[..=current]
        .iter()
        .filter(|token| token.code() || token.text.starts_with('"'))
        .collect();
    named_imports(&code)
        .any(|clause| clause.source.range == active.range)
        .then_some(active)
}

pub(super) fn module_import_paths(
    source: &Source<'_>,
    token: &Token<'_>,
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Vec<Value> {
    let start = token.range.start + 1;
    let end = token.range.end - usize::from(token.quoted());
    let text = &token.text[1..token.text.len() - usize::from(token.quoted())];
    let (prefix, suffix) = text.split_at(cursor - start);
    if prefix.starts_with('/') || prefix.contains([':', '\\']) {
        return Vec::new();
    }
    let (parent, name) = prefix.rsplit_once('/').unwrap_or(("", prefix));
    let Some(directory) = workspace
        .entry
        .parent()
        .map(|path| normalize(&path.join(parent)))
    else {
        return Vec::new();
    };
    let separator = suffix.find('/');
    let range = source.range(
        cursor - name.len(),
        separator.map_or(end, |i| cursor + i + 1),
    );
    let mut paths = BTreeMap::new();
    let mut add = |entry: &str, folder: bool| {
        if !entry.starts_with(name)
            || entry.starts_with('.') && !name.starts_with('.')
            || !folder && separator.is_some()
        {
            return;
        }
        let label = if folder {
            format!("{entry}/")
        } else {
            entry.to_owned()
        };
        let escaped = json!(label).to_string();
        let mut replacement = escaped[1..escaped.len() - 1].to_owned();
        if !folder && !token.quoted() {
            replacement.push('"');
        }
        let mut item = json!({
            "label": label, "kind": if folder { 19 } else { 17 },
            "textEdit": { "range": range, "newText": replacement },
        });
        if folder {
            item["command"] =
                json!({"title": "Suggest import paths", "command": "editor.action.triggerSuggest"});
        }
        paths.insert(label, item);
    };
    let current = normalize(&workspace.entry);
    let sdk_directories = xrack_ir::modules::import_search_roots(Path::new(parent))
        .into_iter()
        .map(|root| normalize(&root.join(parent)));
    for directory in std::iter::once(directory).chain(sdk_directories) {
        for file in fs::read_dir(&directory).into_iter().flatten().flatten() {
            let path = file.path();
            if let Some(label) = path.file_name().and_then(|name| name.to_str())
                && label.starts_with(name)
            {
                if path.is_dir() {
                    add(label, true);
                } else if path != current
                    && (path.extension().is_some_and(|ext| ext == "xr")
                        || xrack_ir::modules::package_entry(&path)
                            .is_ok_and(|entry| entry.is_some()))
                {
                    add(label, false);
                }
            }
        }
        for path in workspace.open.keys().filter(|path| **path != current) {
            if let Ok(relative) = path.strip_prefix(&directory) {
                let mut parts = relative.components();
                if let Some(entry) = parts.next().and_then(|part| part.as_os_str().to_str()) {
                    let folder = parts.next().is_some();
                    if folder || path.extension().is_some_and(|ext| ext == "xr") {
                        add(entry, folder);
                    }
                }
            }
        }
    }
    paths.into_values().take(256).collect()
}

fn import_input(path: &Path, source: &str, available: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let relative: PathBuf = serde_json::from_str(source).ok()?;
    if relative.is_absolute() {
        return None;
    }
    let requested = xrack_ir::modules::resolve_import_path(path, &relative, available);
    match xrack_ir::modules::package_entry(&requested).ok()? {
        Some(entry) => Some(entry),
        None if requested.extension().is_some_and(|ext| ext == "xr") => Some(requested),
        None => None,
    }
}

fn source_links(text: &str, workspace: &Workspace<'_>) -> Vec<(Range<usize>, String)> {
    let tokens = editor_tokens::scan(text);
    let code: Vec<_> = tokens
        .iter()
        .filter(|token| token.code() || token.quoted())
        .collect();
    let imports = preamble(&code).filter_map(|item| {
        let (token, path) = match item {
            Preamble::Named(clause) => (clause.source, workspace.module_path(clause.source.text)?),
            Preamble::Font(token) => {
                let path: PathBuf = serde_json::from_str(token.text).ok()?;
                if path.is_absolute() {
                    return None;
                }
                (token, normalize(&workspace.entry.parent()?.join(path)))
            }
            Preamble::Translations => return None,
        };
        // An unsaved buffer can be a valid import before the file exists on disk.
        if !workspace.open.contains_key(&path) && !path.is_file() {
            return None;
        }
        let uri = workspace.uri(&path)?;
        Some((token.range.start + 1..token.range.end - 1, uri))
    });
    let assets = tokens
        .windows(3)
        .enumerate()
        .filter_map(|(index, window)| {
            let [resource, open, token] = window else {
                return None;
            };
            let (extensions, delimiter) = scene_asset_extensions(&tokens, index)?;
            (delimiter.contains(&open.text) && token.quoted()).then_some((
                resource.text == "@texture-url",
                token,
                extensions,
            ))
        })
        .flat_map(|(texture, token, extensions)| {
            let spelling = &token.text[1..token.text.len() - 1];
            let faces = texture && spelling.contains(';');
            let mut start = token.range.start + 1;
            let mut links = Vec::new();
            let mut link = |part: &str| {
                let range = start..start + part.len();
                start = range.end + 1;
                let spelling: String = serde_json::from_str(&format!("\"{part}\"")).ok()?;
                let pattern = texture && !faces && spelling.contains("%p");
                let spelling = if pattern {
                    spelling.replace("%p", xrack_parser::texture_source::CUBE_FACE_NAMES[0])
                } else {
                    spelling
                };
                let extensions = if faces || pattern {
                    xrack_parser::texture_source::CUBE_FACE_EXTENSIONS
                } else {
                    extensions
                };
                let relative = Path::new(&spelling);
                if relative.is_absolute()
                    || spelling.contains(':')
                    || !matches_asset_extension(relative, extensions)
                {
                    return None;
                }
                let path = normalize(&workspace.entry.parent()?.join(relative));
                path.is_file().then_some(())?;
                Some((range, workspace.uri(&path)?))
            };
            if faces {
                links.extend(spelling.split(';').filter_map(&mut link));
            } else {
                links.extend(link(spelling));
            }
            links
        });
    imports.chain(assets).collect()
}

pub(crate) fn document_links(text: &str, workspace: &Workspace<'_>) -> Value {
    let source = Source::new(text);
    json!(
        source_links(text, workspace)
            .into_iter()
            .map(|(range, target)| {
                json!({"range": source.range(range.start, range.end), "target": target})
            })
            .collect::<Vec<_>>()
    )
}

fn scene_asset_extensions(
    tokens: &[Token<'_>],
    index: usize,
) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match tokens.get(index)?.text {
        "@mesh-url" => Some((MESH_SOURCE_EXTENSIONS, &["("])),
        "@environment-url" => Some((&["hdr", "ktx", "ktx2"], &["("])),
        "@instance-table-url" => Some((&["xml", "bin"], &["("])),
        "@particle-shape-url" => Some((&["cbor"], &["("])),
        "@text-file" => Some((&[], &["("])),
        "@shader-url" | "@material-shader-url" | "@sky-shader-url" => Some((&["wgsl"], &["("])),
        "@texture-url"
            if index >= 2
                && matches!(tokens[index - 1].text, ":" | "<-")
                && match tokens[index - 2].text {
                    "skybox-texture" => enclosing_block(tokens, index)
                        .and_then(|open| tokens.get(open.checked_sub(1)?))
                        .is_some_and(|kind| kind.text == "SceneView3D"),
                    "texture" => enclosing_block(tokens, index)
                        .and_then(|row| inline_scene_list(tokens, row))
                        .is_some_and(|(member, _)| member == "reflection-probes"),
                    _ => false,
                } =>
        {
            Some((&["ktx", "ktx2"], &["("]))
        }
        "@texture-url" => Some((&["png", "jpg", "jpeg", "webp", "ktx", "ktx2"], &["("])),
        "@image-url"
            if index >= 2
                && matches!(
                    tokens[index - 2].text,
                    "scene-lut" | "sprite" | "color-table"
                )
                && matches!(tokens[index - 1].text, ":" | "<-") =>
        {
            Some((&["png"], &["("]))
        }
        "@image-url" => Some((&["png", "svg", "gif"], &["("])),
        "source"
            if enclosing_block(tokens, index)
                .and_then(|open| tokens.get(open.checked_sub(1)?))
                .is_some_and(|kind| kind.text == "MeshLoader3D") =>
        {
            Some((MESH_SOURCE_EXTENSIONS, &[":", "<-"]))
        }
        _ => None,
    }
}

fn matches_asset_extension(path: &Path, extensions: &[&str]) -> bool {
    extensions.is_empty()
        || path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                extensions
                    .iter()
                    .any(|expected| ext.eq_ignore_ascii_case(expected))
            })
}

pub(super) fn scene_asset_selector_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: Option<&Workspace<'_>>,
) -> Option<Vec<Value>> {
    let (field, kind, literal) = tokens.windows(3).enumerate().find_map(|(index, tokens)| {
        let [field, colon, string] = tokens else {
            return None;
        };
        (matches!(
            field.text,
            "animation"
                | "animation-to"
                | "material-variant"
                | "clip"
                | "root-node"
                | "mode"
                | "node"
        ) && matches!(colon.text, ":" | "<-")
            && string.text.starts_with('"')
            && string.blocks_completion(cursor))
        .then_some((index, field.text, string))
    })?;
    let open = enclosing_block(tokens, field)?;
    if !name(tokens.get(open.checked_sub(1)?)?.text) {
        return None;
    }
    let emission_animation = open
        .checked_sub(3)
        .and_then(|start| tokens.get(start..open))
        .is_some_and(|prefix| {
            prefix[0].text == "emission-animation" && matches!(prefix[1].text, ":" | "<-")
        });
    let mut node_filter = MeshNodeFilter::All;
    let row = if emission_animation && matches!(kind, "clip" | "node") {
        open
    } else if matches!(kind, "clip" | "root-node" | "mode" | "node") {
        let array = enclosing_array(tokens, open)?;
        let prefix = tokens.get(array.checked_sub(2)?..array)?;
        let property = match (kind, prefix[0].text) {
            ("node", "imported-light-overrides") => {
                node_filter = MeshNodeFilter::Light;
                "imported-light-overrides"
            }
            ("node", "imported-camera-overrides") => {
                node_filter = MeshNodeFilter::Camera;
                "imported-camera-overrides"
            }
            ("node", _) => "animation-node-overrides",
            _ => "animation-layers",
        };
        if prefix[0].text != property || !matches!(prefix[1].text, ":" | "<-") {
            return None;
        }
        enclosing_block(tokens, array)?
    } else {
        open
    };
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    if kind == "mode" {
        return Some(
            xrack_parser::builtins::SCENE_ANIMATION_LAYER_MODES
                .iter()
                .filter(|mode| mode.starts_with(prefix))
                .map(|mode| {
                    json!({
                        "label": mode, "kind": 12, "detail": "glTF animation layer mode",
                        "textEdit": {"range": range, "newText": mode},
                    })
                })
                .collect(),
        );
    }
    let workspace = workspace?;
    let path = scene_row_asset_with_bindings(tokens, row)?;
    if matches!(kind, "root-node" | "node") {
        return mesh_node_selector_items(source, literal, cursor, &path, workspace, node_filter);
    }
    gltf_selector_items(
        source,
        literal,
        cursor,
        &path,
        workspace,
        kind == "material-variant",
    )
}

fn gltf_selector_items(
    source: &Source<'_>,
    literal: &Token<'_>,
    cursor: usize,
    path: &str,
    workspace: &Workspace<'_>,
    variants: bool,
) -> Option<Vec<Value>> {
    let metadata = scene_metadata(path, workspace)?;
    let (selectors, detail) = if variants {
        (
            metadata.material_variant_selectors(),
            "glTF material variant",
        )
    } else {
        (metadata.animation_selectors(), "glTF animation clip")
    };
    Some(asset_selector_items(
        source, literal, cursor, selectors, detail,
    ))
}

fn asset_selector_items(
    source: &Source<'_>,
    literal: &Token<'_>,
    cursor: usize,
    selectors: Vec<String>,
    detail: &str,
) -> Vec<Value> {
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    selectors
        .into_iter()
        .filter(|label| label.starts_with(prefix))
        .map(|label| {
            let replacement = json!(label).to_string();
            json!({
                "label": label, "kind": 12, "detail": detail,
                "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]},
            })
        })
        .collect()
}

fn enclosing_block(tokens: &[Token<'_>], before: usize) -> Option<usize> {
    let mut nested = 0usize;
    (0..before).rev().find(|&index| {
        let token = &tokens[index];
        if token.code() {
            match token.text {
                "}" => nested += 1,
                "{" if nested == 0 => return true,
                "{" => nested -= 1,
                _ => {}
            }
        }
        false
    })
}

enum RowMesh {
    Asset(String),
    Primitive(String),
}

fn scene_row_asset(tokens: &[Token<'_>], open: usize) -> Option<String> {
    match scene_row_mesh(tokens, open)? {
        RowMesh::Asset(path) => Some(path),
        RowMesh::Primitive(_) => None,
    }
}

fn scene_row_mesh(tokens: &[Token<'_>], open: usize) -> Option<RowMesh> {
    let mut depth = 0usize;
    for (offset, token) in tokens[open + 1..].iter().enumerate() {
        if !token.code() {
            continue;
        }
        match token.text {
            "{" => depth += 1,
            "}" if depth == 0 => break,
            "}" => depth -= 1,
            "mesh" if depth == 0 => {
                let start = open + offset + 1;
                let Some([_, colon, value]) = tokens.get(start..start + 3) else {
                    continue;
                };
                if !matches!(colon.text, ":" | "<-") {
                    continue;
                }
                if value.quoted() {
                    let key: String = serde_json::from_str(value.text).ok()?;
                    if xrack_parser::builtins::scene_primitive_slots(&key).is_some() {
                        return Some(RowMesh::Primitive(key));
                    }
                    continue;
                }
                let Some([paren, path, end]) = tokens.get(start + 3..start + 6) else {
                    continue;
                };
                if value.text == "@mesh-url"
                    && paren.text == "("
                    && matches!(end.text, ")" | ",")
                    && path.quoted()
                {
                    return serde_json::from_str::<String>(path.text)
                        .ok()
                        .map(RowMesh::Asset);
                }
            }
            _ => {}
        }
    }
    None
}

fn spatial_instance_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(SceneRowReference<'a>, bool)> {
    let (field, literal) = spatial_reference_literal(tokens, cursor, "instance-of")
        .or_else(|| spatial_reference_literal(tokens, cursor, "instance-root"))?;
    let origin = enclosing_block(tokens, field)?;
    if tokens.get(origin.checked_sub(1)?)?.text != "Model3D" {
        return None;
    }
    let view = enclosing_spatial_view(tokens, origin)?;
    let coordinate_root = tokens[field].text == "instance-root";
    let has_value = |row, property| {
        literal_field_value(tokens, row, property)
            .and_then(|value| tokens.get(value))
            .is_some_and(|value| value.text != r#""""#)
    };
    let follows_prototype = |row| has_value(row, "instance-of");
    let links = follows_prototype(origin);
    let exclude = if coordinate_root && !links {
        view
    } else {
        origin
    };
    let mut targets = spatial_node_targets(tokens, view, exclude, coordinate_root && links);
    targets.retain(|_, target| {
        let Some((row, kind)) = target.and_then(|id| spatial_declaration(tokens, id)) else {
            return false;
        };
        if has_value(row, "lod-of") {
            return false;
        }
        coordinate_root
            || kind == "Model3D"
                && !follows_prototype(row)
                && ["mesh", "mesh-asset", "geometry"]
                    .into_iter()
                    .any(|name| has_value(row, name))
    });
    Some((SceneRowReference { literal, targets }, coordinate_root))
}

pub(super) fn spatial_instance_reference_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    spatial_instance_reference(tokens, cursor)?
        .0
        .definition(source, uri)
}

pub(super) fn scene_instance_reference_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    if let Some((reference, coordinate_root)) = spatial_instance_reference(tokens, cursor) {
        let detail = if coordinate_root {
            "Scene instance coordinate root"
        } else {
            "Scene model prototype"
        };
        return Some(reference.values(source, cursor, detail));
    }
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (matches!(field.text, "instance-of" | "instance-root")
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let root = tokens[field].text == "instance-root";
    let row = enclosing_block(tokens, field)?;
    let record = tokens.get(row.checked_sub(1)?)?.text;
    if !name(record) {
        return None;
    }
    let list = enclosing_array(tokens, row)?;
    let mut depth = 0usize;
    let mut candidates = BTreeMap::new();
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(list + 1)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" => {
                if depth == 0
                    && tokens
                        .get(index - 1)
                        .is_some_and(|token| token.text == record)
                    && let Some(label) = scene_row_string(tokens, index, "id")
                    && !label.is_empty()
                {
                    let links = scene_row_field(tokens, index, "instance-of")
                        .is_some_and(|target| target.text != r#""""#);
                    let alternative = scene_row_field(tokens, index, "lod-of")
                        .is_some_and(|target| target.text != r#""""#);
                    let eligible = !alternative
                        && if root {
                            index != row || !links
                        } else {
                            index != row
                                && !links
                                && scene_row_field(tokens, index, "mesh")
                                    .is_some_and(|mesh| mesh.text != r#""""#)
                        };
                    candidates
                        .entry(label)
                        .and_modify(|valid| *valid = false)
                        .or_insert(eligible);
                }
                depth += 1;
            }
            "[" | "(" => depth += 1,
            "]" | "}" | ")" if depth == 0 => break,
            "]" | "}" | ")" => depth -= 1,
            _ => {}
        }
    }
    let detail = if root {
        "Scene instance coordinate root"
    } else {
        "Scene model prototype"
    };
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    Some(
        candidates
            .into_iter()
            .filter(|(label, valid)| *valid && label.starts_with(prefix))
            .map(|(label, _)| {
                let replacement = json!(label).to_string();
                json!({
                    "label": label, "kind": 12, "detail": detail,
                    "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]},
                })
            })
            .collect(),
    )
}

fn enclosing_array(tokens: &[Token<'_>], before: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens[..before]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "]" | "}" | ")" => depth += 1,
            "[" if depth == 0 => return Some(index),
            "{" | "(" if depth == 0 => return None,
            "[" | "{" | "(" => depth -= 1,
            _ => {}
        }
    }
    None
}

fn scene_row_string(tokens: &[Token<'_>], open: usize, name: &str) -> Option<String> {
    let value = scene_row_field(tokens, open, name)?;
    serde_json::from_str(value.text).ok()
}

fn scene_row_field<'a>(tokens: &'a [Token<'_>], open: usize, name: &str) -> Option<&'a Token<'a>> {
    let mut depth = 0usize;
    for (offset, token) in tokens[open + 1..]
        .iter()
        .enumerate()
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" if depth == 0 => break,
            "}" | "]" | ")" => depth -= 1,
            field if depth == 0 && field == name => {
                let start = open + offset + 2;
                let [colon, value] = tokens.get(start..start + 2)? else {
                    return None;
                };
                if matches!(colon.text, ":" | "<-") {
                    return Some(value);
                }
            }
            _ => {}
        }
    }
    None
}

fn literal_field_value(tokens: &[Token<'_>], open: usize, name: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open + 1) {
        if !token.code() {
            continue;
        }
        match token.text {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" if depth == 0 => return None,
            "}" | "]" | ")" => depth -= 1,
            field
                if depth == 0
                    && field == name
                    && matches!(tokens.get(index + 1)?.text, ":" | "<-") =>
            {
                return Some(index + 2);
            }
            _ => {}
        }
    }
    None
}

fn literal_scene_rows(tokens: &[Token<'_>], view: usize, property: &str) -> Vec<usize> {
    let Some(array) = literal_field_value(tokens, view, property)
        .filter(|&array| tokens.get(array).is_some_and(|token| token.text == "["))
    else {
        return Vec::new();
    };
    scene_array_rows(tokens, array)
}

fn scene_array_rows(tokens: &[Token<'_>], array: usize) -> Vec<usize> {
    let mut rows = Vec::new();
    let mut depth = 0usize;
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(array + 1)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" if depth == 0 => {
                rows.push(index);
                depth += 1;
            }
            "{" | "[" | "(" => depth += 1,
            "]" | "}" | ")" if depth == 0 => break,
            "]" | "}" | ")" => depth -= 1,
            _ => {}
        }
    }
    rows
}

/// Follow static scene properties through prepared and combined scene expressions.
fn scene_view_rows(tokens: &[Token<'_>], view: usize, property: &str) -> Option<Vec<usize>> {
    scene_rows(tokens, view, property, false)
}

fn scene_rows(
    tokens: &[Token<'_>],
    view: usize,
    property: &str,
    complete: bool,
) -> Option<Vec<usize>> {
    let mut pending = vec![literal_field_value(tokens, view, property)?];
    let mut visited = BTreeSet::new();
    let mut rows = None::<Vec<usize>>;
    while let Some(expression) = pending.pop() {
        if !visited.insert(expression) {
            if complete {
                return None;
            }
            continue;
        }
        if complete {
            let end = scene_expression_end(tokens, expression)?;
            if !matches!(tokens.get(end)?.text, "," | ")" | ";" | "}") {
                return None;
            }
        }
        if !complete
            && matches!(property, "color-attachments" | "subpasses")
            && let Some((left, right)) = scene_conditional_arms(tokens, expression)
        {
            pending.extend([right, left]);
            continue;
        }
        match tokens.get(expression).map(|token| token.text) {
            Some("[") => rows
                .get_or_insert_with(Vec::new)
                .extend(scene_array_rows(tokens, expression)),
            Some("root") => {
                let Some([dot, member]) = tokens.get(expression + 1..expression + 3) else {
                    continue;
                };
                if dot.text != "." || !name(member.text) {
                    continue;
                }
                if let Some(next) = component_scene_field(tokens, view, member.text) {
                    pending.push(next);
                } else if complete {
                    return None;
                }
            }
            Some("Scene3D") if property == "model" => {
                let Some([dot, function, open]) = tokens.get(expression + 1..expression + 4) else {
                    continue;
                };
                if dot.text == "." && open.text == "(" {
                    let argument = expression + 4;
                    match function.text {
                        "prepare" => pending.push(argument),
                        "combine" => {
                            if let Some(next) = second_scene_argument(tokens, argument) {
                                pending.push(next);
                            } else if complete {
                                return None;
                            }
                            pending.push(argument);
                        }
                        _ => {}
                    }
                }
            }
            _ if complete => return None,
            _ => {}
        }
    }
    rows
}

fn scene_conditional_arms(tokens: &[Token<'_>], start: usize) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut nested = 0usize;
    let mut first = None;
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(start)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "[" | "(" | "{" => depth += 1,
            "]" | ")" | "}" if depth == 0 => break,
            "]" | ")" | "}" => depth -= 1,
            "," | ";" if depth == 0 => break,
            "?" if depth == 0 => {
                if first.is_none() {
                    first = Some(index + 1);
                } else {
                    nested += 1;
                }
            }
            ":" if depth == 0 && first.is_some() => {
                if nested == 0 {
                    return Some((first?, index + 1));
                }
                nested -= 1;
            }
            _ => {}
        }
    }
    None
}

fn scene_expression_end(tokens: &[Token<'_>], start: usize) -> Option<usize> {
    if tokens.get(start)?.text == "root" && tokens.get(start + 1)?.text == "." {
        return Some(start + 3);
    }
    let open = if tokens[start].text == "[" {
        start
    } else {
        let [scene, dot, function, paren] = tokens.get(start..start + 4)? else {
            return None;
        };
        if scene.text != "Scene3D"
            || dot.text != "."
            || paren.text != "("
            || !matches!(function.text, "prepare" | "combine")
        {
            return None;
        }
        start + 3
    };
    delimited_expression_end(tokens, open)
}

fn delimited_expression_end(tokens: &[Token<'_>], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token.text {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn component_scene_field(tokens: &[Token<'_>], view: usize, member: &str) -> Option<usize> {
    literal_field_value(tokens, scene_component(tokens, view)?.0, member)
}

fn scene_component<'a>(tokens: &[Token<'a>], view: usize) -> Option<(usize, &'a str)> {
    let mut container = view;
    loop {
        container = enclosing_block(tokens, container)?;
        let component = tokens[..container]
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, token)| token.code())
            .take_while(|(_, token)| !matches!(token.text, "{" | "}" | ";"))
            .find(|(_, token)| token.text == "component");
        if let Some((index, _)) = component {
            return Some((container, tokens.get(index + 1)?.text));
        }
    }
}

fn scene_source_viewport_id<'a>(tokens: &'a [Token<'a>], kind: usize) -> Option<&'a Token<'a>> {
    let [id, separator] = tokens.get(kind.checked_sub(2)?..kind)? else {
        return None;
    };
    (separator.text == ":=").then_some(id)
}

fn scene_source_view(
    tokens: &[Token<'_>],
    component: &str,
    viewport: Option<&str>,
) -> Option<usize> {
    let mut views = tokens.windows(2).enumerate().filter_map(|(index, pair)| {
        if pair[0].text != "SceneView3D"
            || pair[1].text != "{"
            || scene_component(tokens, index + 1)?.1 != component
        {
            return None;
        }
        let label = scene_source_viewport_id(tokens, index).map(|token| token.text);
        (label == viewport).then_some(index + 1)
    });
    let view = views.next()?;
    if views.next().is_some() {
        return None;
    }
    Some(view)
}

const EULER_PREFIX: &[&str] = &[
    "Quaternion3D",
    ".",
    "from-euler",
    "(",
    "Vector3D",
    ".",
    "new",
    "(",
];
const EULER_AXES: [&str; 3] = ["pitch", "yaw", "roll"];
const EULER_SUFFIX: &[&str] = &[")", ")"];

pub(crate) fn scene_object_source(
    text: &str,
    component: &str,
    viewport: Option<&str>,
    object: &str,
) -> Option<Value> {
    let tokens: Vec<_> = editor_tokens::scan(text)
        .into_iter()
        .filter(|token| token.code() || token.quoted())
        .collect();
    let view = scene_source_view(&tokens, component, viewport)?;
    if let Some((node, id)) = spatial_source_node(&tokens, view, object) {
        return Some(spatial_source_info(text, &tokens, view, node, id));
    }
    let rows = scene_rows(&tokens, view, "model", true)?;
    let mut matches = rows.into_iter().filter(|&row| {
        literal_field_value(&tokens, row, "id").is_some_and(|index| {
            matches!(tokens.get(index + 1).map(|t| t.text), Some("," | "}"))
                && scene_row_string(&tokens, row, "id").as_deref() == Some(object)
        })
    });
    let row = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let id = scene_row_field(&tokens, row, "id")?;
    let source = Source::new(text);
    let uses_orientation = literal_field_value(&tokens, row, "orientation").is_some();
    let fields = [
        "x", "y", "z", "yaw", "pitch", "roll", "scale-x", "scale-y", "scale-z",
    ]
    .into_iter()
    .filter(|field| !uses_orientation || !EULER_AXES.contains(field))
    .filter_map(|field| {
        let start = literal_field_value(&tokens, row, field)?;
        let negative = tokens.get(start)?.text == "-";
        let number = start + usize::from(negative);
        if !matches!(tokens.get(number + 1)?.text, "," | "}") {
            return None;
        }
        let literal = tokens.get(number)?.text;
        if !literal.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return None;
        }
        let value: f64 = literal.parse().ok()?;
        if !value.is_finite() {
            return None;
        }
        let start = tokens[start].range.start;
        let end = tokens[number].range.end;
        if negative
            && !text[start + 1..tokens[number].range.start]
                .trim()
                .is_empty()
        {
            return None;
        }
        Some(json!({
            "name": field,
            "range": source.range(start, end),
            "literal": &text[start..end],
            "value": if negative { -value } else { value },
        }))
    })
    .chain(spatial_literal_fields(
        text,
        &source,
        &tokens,
        row,
        "orientation",
        EULER_PREFIX,
        EULER_AXES,
        EULER_SUFFIX,
    ))
    .collect::<Vec<_>>();
    Some(json!({
        "range": source.range(id.range.start + 1, id.range.end - 1),
        "fields": fields,
        "quaternionRotation": uses_orientation,
        "asset": scene_object_mesh(text, &source, &tokens, view, row),
    }))
}

/// An imported viewport carries the interpreter's source location for each
/// declaration. Require that exact location and a matching authored node ID.
pub(crate) fn scene_object_source_at(
    text: &str,
    line: usize,
    column: usize,
    object: &str,
) -> Option<Value> {
    let offset = source_location_offset(text, line, column)?;
    let label = object.rsplit('/').next()?;
    let tokens: Vec<_> = editor_tokens::scan(text)
        .into_iter()
        .filter(|token| token.code() || token.quoted())
        .collect();
    let (index, [id, _, _, _]) =
        tokens
            .array_windows()
            .enumerate()
            .find(|(_, [id, separator, kind, open])| {
                id.range.start == offset
                    && id.text == label
                    && separator.text == ":="
                    && is_spatial_source_kind(kind.text)
                    && open.text == "{"
            })?;
    let node = index + 3;
    delimited_expression_end(&tokens, node)?;
    Some(spatial_source_info(text, &tokens, node, node, id))
}

fn source_location_offset(text: &str, line: usize, column: usize) -> Option<usize> {
    if line == 0 {
        return None;
    }
    let mut lines = text.split_inclusive('\n');
    let mut start = 0;
    for _ in 1..line {
        start += lines.next()?.len();
    }
    let column = lines.next()?.char_indices().nth(column.checked_sub(1)?)?.0;
    Some(start + column)
}

/// Locate the plane that produced a cap, keeping computed sources read-only.
pub(crate) fn scene_section_source(
    text: &str,
    component: Option<&str>,
    viewport: Option<&str>,
    location: Option<(usize, usize)>,
    row: Option<usize>,
    equation: [f64; 4],
) -> Option<Value> {
    let tokens: Vec<_> = editor_tokens::scan(text)
        .into_iter()
        .filter(|token| token.code() || token.quoted())
        .collect();
    let view = if let Some((line, column)) = location {
        let offset = source_location_offset(text, line, column)?;
        tokens.windows(2).enumerate().find_map(|(index, pair)| {
            if pair[0].text != "SceneView3D" || pair[1].text != "{" {
                return None;
            }
            let id = scene_source_viewport_id(&tokens, index);
            (id.map(|id| id.text) == viewport
                && (pair[0].range.start == offset || id.is_some_and(|id| id.range.start == offset)))
            .then_some(index + 1)
        })?
    } else {
        scene_source_view(&tokens, component?, viewport)?
    };
    let (owner, point_member, normal_member) = if let Some(row) = row {
        (literal_section_row(&tokens, view, row)?, "point", "normal")
    } else {
        (view, "section-point", "section-normal")
    };
    let point_token = tokens.get(literal_field_value(&tokens, owner, point_member)?)?;
    let source = Source::new(text);
    let range = source.range(point_token.range.start, point_token.range.end);
    let fields = spatial_literal_fields(
        text,
        &source,
        &tokens,
        owner,
        point_member,
        &["Point3D", ".", "new", "("],
        ["x", "y", "z"],
        &[")"],
    );
    let normal = spatial_literal_fields(
        text,
        &source,
        &tokens,
        owner,
        normal_member,
        &["Vector3D", ".", "new", "("],
        ["x", "y", "z"],
        &[")"],
    );
    let literal_values = |fields: &[Value]| {
        let [x, y, z] = fields else { return None };
        Some([
            x["value"].as_f64()?,
            y["value"].as_f64()?,
            z["value"].as_f64()?,
        ])
    };
    let Some(edit) = literal_values(&fields)
        .zip(literal_values(&normal))
        .and_then(|(point, normal)| {
            let scale = normal.into_iter().map(f64::abs).fold(0.0, f64::max);
            if scale == 0.0 {
                return None;
            }
            let normal = normal.map(|value| value / scale);
            let norm = normal
                .into_iter()
                .map(|value| value * value)
                .sum::<f64>()
                .sqrt();
            let normal = normal.map(|value| value / norm);
            let offset = point
                .into_iter()
                .zip(normal)
                .map(|(p, n)| p * n)
                .sum::<f64>();
            let [a, b, c] = normal;
            // Compare against the runtime plane to avoid editing a declaration
            // whose underlying model row was changed by a running callback.
            let matches = [a, b, c, -offset]
                .into_iter()
                .zip(equation)
                .all(|(authored, live)| {
                    (authored - live).abs()
                        <= f64::from(f32::EPSILON) * 4.0 * authored.abs().max(1.0)
                });
            matches.then_some((normal, offset))
        })
    else {
        return Some(json!({"range": range, "fields": []}));
    };
    let (normal, offset) = edit;
    Some(json!({
        "range": range,
        "fields": fields,
        "normal": normal,
        "offset": offset,
    }))
}

fn literal_section_row(tokens: &[Token<'_>], view: usize, row: usize) -> Option<usize> {
    let mut array = literal_field_value(tokens, view, "section-planes")?;
    if tokens.get(array)?.text == "root" {
        let [dot, member, end] = tokens.get(array + 1..array + 4)? else {
            return None;
        };
        if dot.text != "." || !name(member.text) || !matches!(end.text, ";" | "}") {
            return None;
        }
        array = component_scene_field(tokens, view, member.text)?;
    }
    if tokens.get(array)?.text != "[" {
        return None;
    }
    let end = delimited_expression_end(tokens, array)?;
    if !matches!(tokens.get(end)?.text, ";" | "}") {
        return None;
    }
    // A mixed array with conditionals or record references has no direct
    // mapping from a live row to an authored record literal.
    let mut at = array + 1;
    let mut found = None;
    let mut index = 0;
    while at < end - 1 {
        if !name(tokens.get(at)?.text) || tokens.get(at + 1)?.text != "{" {
            return None;
        }
        if index == row {
            found = Some(at + 1);
        }
        at = delimited_expression_end(tokens, at + 1)?;
        if tokens.get(at)?.text == "," {
            at += 1;
        } else if at != end - 1 {
            return None;
        }
        index += 1;
    }
    found
}

fn is_spatial_source_kind(kind: &str) -> bool {
    xrack_parser::builtins::ItemKind::from_name(kind).is_some_and(|kind| kind.is_spatial())
}

fn spatial_source_info(
    text: &str,
    tokens: &[Token<'_>],
    view: usize,
    node: usize,
    id: &Token<'_>,
) -> Value {
    let source = Source::new(text);
    let fields = [
        (
            "position",
            &["Point3D", ".", "new", "("][..],
            ["x", "y", "z"],
            &[")"][..],
        ),
        (
            "scale",
            &["Vector3D", ".", "new", "("][..],
            ["scale-x", "scale-y", "scale-z"],
            &[")"][..],
        ),
        (
            "size",
            &["Vector3D", ".", "new", "("][..],
            ["size-x", "size-y", "size-z"],
            &[")"][..],
        ),
        ("orientation", EULER_PREFIX, EULER_AXES, EULER_SUFFIX),
    ]
    .into_iter()
    .filter(|(member, ..)| *member != "size" || tokens[node - 1].text == "CollisionShape3D")
    .flat_map(|(member, prefix, names, suffix)| {
        spatial_literal_fields(text, &source, tokens, node, member, prefix, names, suffix)
    })
    .collect::<Vec<_>>();
    let bindings = [
        "position",
        "orientation",
        "scale",
        "size",
        "mesh",
        "material",
        "material-slots",
    ]
    .into_iter()
    .filter(|name| {
        literal_field_value(tokens, node, name).is_some_and(|value| tokens[value - 1].text == "<-")
    })
    .collect::<Vec<_>>();
    json!({
        "range": source.range(id.range.start, id.range.end),
        "fields": fields,
        "quaternionRotation": true,
        "asset": scene_object_mesh(text, &source, tokens, view, node),
        "bindings": bindings,
    })
}

fn spatial_source_node<'a, 't>(
    tokens: &'t [Token<'a>],
    mut parent: usize,
    object: &str,
) -> Option<(usize, &'t Token<'a>)> {
    let mut names = object.split('/').peekable();
    while let Some(segment) = names.next() {
        if !name(segment) {
            return None;
        }
        let end = delimited_expression_end(tokens, parent)?;
        let mut at = parent + 1;
        let mut found = None;
        while at < end - 1 {
            if let Some([id, separator, kind, open]) = tokens.get(at..at + 4)
                && id.text == segment
                && separator.text == ":="
                && open.text == "{"
                && is_spatial_source_kind(kind.text)
            {
                if found.replace((at + 3, id)).is_some() {
                    return None;
                }
                at = delimited_expression_end(tokens, at + 3)?;
            } else if matches!(tokens[at].text, "{" | "[" | "(") {
                at = delimited_expression_end(tokens, at)?;
            } else {
                at += 1;
            }
        }
        let (node, id) = found?;
        if names.peek().is_none() {
            return Some((node, id));
        }
        parent = node;
    }
    None
}

fn spatial_literal_fields(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    node: usize,
    member: &str,
    prefix: &[&str],
    names: [&str; 3],
    suffix: &[&str],
) -> Vec<Value> {
    let Some(start) = literal_field_value(tokens, node, member) else {
        return Vec::new();
    };
    if !tokens
        .iter()
        .skip(start)
        .take(prefix.len())
        .map(|token| token.text)
        .eq(prefix.iter().copied())
    {
        return Vec::new();
    }
    let mut at = start + prefix.len();
    let mut fields = Vec::new();
    for (index, name) in names.into_iter().enumerate() {
        let segment = at;
        while tokens
            .get(at)
            .is_some_and(|token| !matches!(token.text, "," | ")" | "}" | ";"))
        {
            if matches!(tokens[at].text, "(" | "[" | "{") {
                let Some(end) = delimited_expression_end(tokens, at) else {
                    return Vec::new();
                };
                at = end;
            } else {
                at += 1;
            }
        }
        if index < 2 && tokens.get(at).is_none_or(|token| token.text != ",") {
            return Vec::new();
        }
        if let Some(literal) = tokens.get(segment..at) {
            let numeric = match literal {
                [value] => Some((false, value)),
                [sign, value] if sign.text == "-" => Some((true, value)),
                _ => None,
            };
            if let Some((negative, value)) = numeric
                && value.code()
                && let Ok(number) = value.text.parse::<f64>()
                && number.is_finite()
            {
                let start = tokens[segment].range.start;
                let end = value.range.end;
                if !negative || text[start + 1..value.range.start].trim().is_empty() {
                    fields.push(json!({
                        "name": name, "range": source.range(start, end),
                        "literal": &text[start..end], "value": if negative { -number } else { number },
                    }));
                }
            }
        }
        if index < 2 {
            at += 1;
        }
    }
    if tokens
        .iter()
        .skip(at)
        .take(suffix.len())
        .map(|token| token.text)
        .eq(suffix.iter().copied())
        && tokens
            .get(at + suffix.len())
            .is_some_and(|token| matches!(token.text, ";" | "}" | ","))
    {
        fields
    } else {
        Vec::new()
    }
}

fn scene_object_mesh(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    view: usize,
    row: usize,
) -> Option<Value> {
    let mut current = row;
    let mut visited = BTreeSet::new();
    let mut mesh = None;
    let mut insertion = None;
    loop {
        if !visited.insert(current) {
            return None;
        }
        if ["geometry", "mesh-asset"]
            .iter()
            .any(|name| literal_field_value(tokens, current, name).is_some())
        {
            return None;
        }
        if mesh.is_none() {
            mesh = literal_field_value(tokens, current, "mesh").map(|value| (value, insertion));
        }
        let end = delimited_expression_end(tokens, current)?;
        let mut index = current + 1;
        let mut base = None;
        while index < end - 1 {
            match tokens[index].text {
                "{" | "[" | "(" => index = delimited_expression_end(tokens, index)?,
                ".." => {
                    base = Some(index);
                    break;
                }
                _ => index += 1,
            }
        }
        let Some(base) = base else { break };
        let [root, dot, member] = tokens.get(base + 1..base + 4)? else {
            return None;
        };
        if root.text != "root"
            || dot.text != "."
            || !matches!(tokens.get(base + 4)?.text, "," | "}")
        {
            return None;
        }
        insertion.get_or_insert(tokens[base].range.start);
        let value = component_scene_field(tokens, view, member.text)?;
        current = value + 1;
        if !name(tokens[value].text) || tokens.get(current)?.text != "{" {
            return None;
        }
        let end = delimited_expression_end(tokens, current)?;
        if !matches!(tokens.get(end)?.text, ";" | "}") {
            return None;
        }
    }
    let (value, insertion) = mesh?;
    let token = tokens.get(value)?;
    let from_file = token.text == "@mesh-url";
    let (reference, end) = if from_file {
        if tokens.get(value + 1)?.text != "(" {
            return None;
        }
        (
            tokens.get(value + 2)?,
            delimited_expression_end(tokens, value + 1)?,
        )
    } else {
        (token, value + 1)
    };
    if !reference.quoted() || !matches!(tokens.get(end)?.text, "," | ";" | "}") {
        return None;
    }
    let path: String = serde_json::from_str(reference.text).ok()?;
    let (start, stop, prefix, suffix) = if let Some(offset) = insertion {
        let suffix = if from_file {
            &text[reference.range.end..tokens[end - 1].range.end]
        } else {
            ")"
        };
        (offset, offset, "mesh: @mesh-url(", format!("{suffix}, "))
    } else if from_file {
        (
            reference.range.start,
            reference.range.end,
            "",
            String::new(),
        )
    } else {
        (
            reference.range.start,
            reference.range.end,
            "@mesh-url(",
            ")".to_owned(),
        )
    };
    Some(json!({
        "path": path,
        "fromFile": from_file,
        "range": source.range(start, stop),
        "literal": &text[start..stop],
        "prefix": prefix,
        "suffix": suffix,
    }))
}

fn second_scene_argument(tokens: &[Token<'_>], first: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(first)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" if depth == 0 => return None,
            "}" | "]" | ")" => depth -= 1,
            "," if depth == 0 => return Some(index + 1),
            _ => {}
        }
    }
    None
}

fn inline_scene_list<'a>(tokens: &[Token<'a>], row: usize) -> Option<(&'a str, usize)> {
    let array = enclosing_array(tokens, row)?;
    let [property, colon] = tokens.get(array.checked_sub(2)?..array)? else {
        return None;
    };
    let view = enclosing_block(tokens, array)?;
    (matches!(colon.text, ":" | "<-") && tokens.get(view.checked_sub(1)?)?.text == "SceneView3D")
        .then_some((property.text, view))
}

fn inline_particle_list<'a>(tokens: &[Token<'a>], row: usize) -> Option<(&'a str, usize)> {
    inline_scene_list(tokens, row).filter(|(property, _)| {
        matches!(
            *property,
            "particle-emitters" | "particle-affectors" | "particle-instance-models"
        )
    })
}

struct SceneParentReference<'a> {
    row: usize,
    node_selector: bool,
    literal: &'a Token<'a>,
    rows: BTreeMap<String, Option<usize>>,
}

fn scene_parent_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneParentReference<'a>> {
    let (field, node_selector, literal) =
        tokens.windows(3).enumerate().find_map(|(index, window)| {
            let [field, colon, literal] = window else {
                return None;
            };
            (matches!(field.text, "parent" | "parent-node")
                && matches!(colon.text, ":" | "<-")
                && literal.text.starts_with('"')
                && literal.blocks_completion(cursor))
            .then_some((index, field.text == "parent-node", literal))
        })?;
    let row = enclosing_block(tokens, field)?;
    let attachment_field = |name| matches!(name, "fog-volumes" | "reflection-probes");
    let view = inline_particle_list(tokens, row)
        .or_else(|| inline_scene_list(tokens, row).filter(|(name, _)| attachment_field(*name)));
    let targets: BTreeSet<_> = if let Some((_, view)) = view {
        scene_view_rows(tokens, view, "model")?
            .into_iter()
            .collect()
    } else {
        // Property-bound attachments may feed several views. Count the same
        // scene row once so two views of one model keep the ID unambiguous.
        tokens
            .windows(2)
            .enumerate()
            .filter(|(_, window)| window[0].text == "SceneView3D" && window[1].text == "{")
            .filter_map(|(index, _)| {
                let view = index + 1;
                if !["fog-volumes", "reflection-probes"]
                    .into_iter()
                    .any(|property| {
                        scene_view_rows(tokens, view, property)
                            .is_some_and(|rows| rows.contains(&row))
                    })
                {
                    return None;
                }
                scene_view_rows(tokens, view, "model")
            })
            .flatten()
            .collect()
    };
    if targets.is_empty() {
        return None;
    }
    let mut names = BTreeMap::new();
    for target in targets {
        if scene_row_string(tokens, target, "lod-of").is_some_and(|id| !id.is_empty()) {
            continue;
        }
        if let Some(id) = scene_row_string(tokens, target, "id").filter(|id| !id.is_empty()) {
            names
                .entry(id)
                .and_modify(|row| *row = None)
                .or_insert(Some(target));
        }
    }
    Some(SceneParentReference {
        row,
        node_selector,
        literal,
        rows: names,
    })
}

pub(super) fn scene_attachment_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: Option<&Workspace<'_>>,
) -> Option<Vec<Value>> {
    let SceneParentReference {
        row,
        node_selector,
        literal,
        rows,
    } = scene_parent_reference(tokens, cursor)?;
    if node_selector {
        let parent = scene_row_string(tokens, row, "parent")?;
        let target = rows.get(&parent).copied().flatten()?;
        let path = scene_row_asset_with_bindings(tokens, target)?;
        return mesh_node_selector_items(
            source,
            literal,
            cursor,
            &path,
            workspace?,
            MeshNodeFilter::All,
        );
    }
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    Some(
        rows.into_iter()
            .filter(|(name, row)| row.is_some() && name.starts_with(prefix))
            .map(|(name, _)| {
                let replacement = json!(name).to_string();
                json!({
                    "label": name, "kind": 12, "detail": "Scene attachment parent",
                    "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]}
                })
            })
            .collect(),
    )
}

pub(super) fn scene_particle_group_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (field.text == "particle-group"
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let (property, view) = inline_particle_list(tokens, enclosing_block(tokens, field)?)?;
    if property != "particle-affectors" {
        return None;
    }
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let groups: BTreeSet<_> = scene_view_rows(tokens, view, "particle-emitters")?
        .into_iter()
        .filter_map(|row| scene_row_string(tokens, row, "particle-group"))
        .filter(|name| !name.is_empty() && name.starts_with(prefix))
        .collect();
    Some(
        groups
            .into_iter()
            .map(|name| {
                let escaped = json!(name).to_string();
                json!({
                    "label": name, "kind": 12, "detail": "Particle emitter group",
                    "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}
                })
            })
            .collect(),
    )
}

pub(super) fn scene_attachment_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    let SceneParentReference {
        node_selector,
        literal,
        rows,
        ..
    } = scene_parent_reference(tokens, cursor)?;
    if node_selector {
        return None;
    }
    let parent: String = serde_json::from_str(literal.text).ok()?;
    let target = rows.get(&parent).copied().flatten()?;
    let id = scene_row_field(tokens, target, "id")?;
    Some(json!({"uri": uri, "range": source.range(id.range.start + 1, id.range.end - 1)}))
}

struct SceneRowReference<'a> {
    literal: &'a Token<'a>,
    targets: BTreeMap<String, Option<&'a Token<'a>>>,
}

fn scene_particle_emitter_scope<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let (field, literal, follow) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (matches!(field.text, "follow-emitter" | "emitter")
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal, field.text == "follow-emitter"))
    })?;
    let row = enclosing_block(tokens, field)?;
    if follow && tokens.get(row.checked_sub(1)?)?.text == "ParticleEmitter3D" {
        let parent = enclosing_block(tokens, row)?;
        let mut targets = BTreeMap::new();
        for (index, [kind, open]) in tokens.array_windows().enumerate().skip(parent + 1) {
            if kind.text != "ParticleEmitter3D"
                || open.text != "{"
                || enclosing_block(tokens, index) != Some(parent)
            {
                continue;
            }
            let candidate = index + 1;
            let explicit = scene_row_field(tokens, candidate, "emitter-id").and_then(|token| {
                let name = serde_json::from_str::<String>(token.text).ok()?;
                (!name.is_empty()).then_some((name, token))
            });
            let named = || {
                let [id, assign] = tokens.get(index.checked_sub(2)?..index)? else {
                    return None;
                };
                (assign.text == ":=").then(|| (id.text.to_owned(), id))
            };
            if let Some((name, token)) = explicit.or_else(named) {
                let source = (candidate != row
                    && scene_row_string(tokens, candidate, "follow-emitter")
                        .is_none_or(|name| name.is_empty()))
                .then_some(token);
                targets
                    .entry(name)
                    .and_modify(|target| *target = None)
                    .or_insert(source);
            }
        }
        return Some(SceneRowReference { literal, targets });
    }
    let candidates = if follow {
        scene_array_rows(tokens, enclosing_array(tokens, row)?)
    } else {
        let view =
            if let Some(("particle-instance-models", view)) = inline_particle_list(tokens, row) {
                view
            } else {
                let mut views = tokens.windows(2).enumerate().filter_map(|(index, pair)| {
                    (pair[0].text == "SceneView3D" && pair[1].text == "{")
                        .then_some(index + 1)
                        .filter(|&view| {
                            scene_view_rows(tokens, view, "particle-instance-models")
                                .is_some_and(|rows| rows.contains(&row))
                        })
                });
                let view = views.next()?;
                if views.next().is_some() {
                    return None;
                }
                view
            };
        scene_view_rows(tokens, view, "particle-emitters")?
    };
    let mut targets = BTreeMap::new();
    for candidate in candidates {
        let Some(id) = scene_row_field(tokens, candidate, "emitter-id") else {
            continue;
        };
        let Ok(name) = serde_json::from_str::<String>(id.text) else {
            continue;
        };
        if !name.is_empty() {
            let source = (!follow
                || row != candidate
                    && scene_row_string(tokens, candidate, "follow-emitter")
                        .is_none_or(|name| name.is_empty()))
            .then_some(id);
            targets
                .entry(name)
                .and_modify(|target| *target = None)
                .or_insert(source);
        }
    }
    Some(SceneRowReference { literal, targets })
}

impl SceneRowReference<'_> {
    fn values(self, source: &Source<'_>, cursor: usize, detail: &str) -> Vec<Value> {
        let Self { literal, targets } = self;
        let prefix = &literal.text[1..cursor - literal.range.start];
        let range = source.range(
            literal.range.start + 1,
            literal.range.end - usize::from(literal.quoted()),
        );
        targets
            .into_iter()
            .filter(|(name, target)| target.is_some() && name.starts_with(prefix))
            .map(|(name, _)| {
                let escaped = json!(name).to_string();
                json!({
                    "label": name, "kind": 12, "detail": detail,
                    "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}
                })
            })
            .collect()
    }

    fn definition(self, source: &Source<'_>, uri: &str) -> Option<Value> {
        let name = serde_json::from_str::<String>(self.literal.text).ok()?;
        let target = self.targets.get(&name).copied().flatten()?;
        let quote = usize::from(target.quoted());
        Some(json!({
            "uri": uri,
            "range": source.range(target.range.start + quote, target.range.end - quote)
        }))
    }
}

pub(super) fn scene_particle_emitter_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(scene_particle_emitter_scope(tokens, cursor)?.values(
        source,
        cursor,
        "Source particle emitter",
    ))
}

pub(super) fn scene_particle_emitter_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    scene_particle_emitter_scope(tokens, cursor)?.definition(source, uri)
}

fn scene_node_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
    fields: &[&str],
    include_source: bool,
    nested_list: Option<&str>,
) -> Option<SceneRowReference<'a>> {
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (fields.contains(&field.text)
            && colon.text == ":"
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let mut row = enclosing_block(tokens, field)?;
    if let Some(name) = nested_list {
        let list = enclosing_array(tokens, row)?;
        let [field, colon] = tokens.get(list.checked_sub(2)?..list)? else {
            return None;
        };
        if field.text != name || colon.text != ":" {
            return None;
        }
        row = enclosing_block(tokens, list)?;
    }
    let list = enclosing_array(tokens, row)?;
    let mut targets = scene_row_targets(tokens, scene_array_rows(tokens, list));
    if !include_source && let Some(id) = scene_row_string(tokens, row, "id") {
        targets.remove(&id);
    }
    Some(SceneRowReference { literal, targets })
}

fn scene_row_targets<'a>(
    tokens: &'a [Token<'a>],
    rows: impl IntoIterator<Item = usize>,
) -> BTreeMap<String, Option<&'a Token<'a>>> {
    let mut targets = BTreeMap::new();
    for candidate in rows {
        if scene_row_string(tokens, candidate, "lod-of").is_some_and(|name| !name.is_empty()) {
            continue;
        }
        let Some(id) = scene_row_field(tokens, candidate, "id") else {
            continue;
        };
        let Ok(name) = serde_json::from_str::<String>(id.text) else {
            continue;
        };
        if !name.is_empty() {
            targets
                .entry(name)
                .and_modify(|target| *target = None)
                .or_insert(Some(id));
        }
    }
    targets
}

fn capture_model_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let index = tokens
        .partition_point(|token| token.range.start < cursor)
        .checked_sub(1)?;
    let literal = tokens.get(index)?;
    if !literal.text.starts_with('"') || !literal.blocks_completion(cursor) {
        return None;
    }
    let array = enclosing_array(tokens, index)?;
    let selection = enclosing_block(tokens, array)?;
    // The list can appear on either side of a conditional in the selection record.
    let mut member = selection + 1;
    let mut at = member;
    while at < array {
        match tokens[at].text {
            "," | ";" => {
                member = at + 1;
                at += 1;
            }
            "{" | "[" | "(" => at = delimited_expression_end(tokens, at)?,
            _ => at += 1,
        }
    }
    if at != array {
        return None;
    }
    let mut binding = tokens[member..array].iter().filter(|token| token.code());
    if !matches!(binding.next()?.text, "include" | "exclude")
        || !matches!(binding.next()?.text, ":" | "<-")
    {
        return None;
    }
    let [field, colon, _record] = tokens.get(selection.checked_sub(3)?..selection)? else {
        return None;
    };
    if !matches!(colon.text, ":" | "<-") {
        return None;
    }
    if field.text == "render-models" {
        let view = enclosing_block(tokens, selection)?;
        if tokens.get(view.checked_sub(1)?)?.text != "SceneView3D" {
            return None;
        }
        let rows = scene_view_rows(tokens, view, "model").unwrap_or_default();
        let mut targets = scene_row_targets(tokens, rows);
        for (name, declaration) in spatial_node_targets(tokens, view, view, false) {
            targets
                .entry(name)
                .and_modify(|existing| *existing = None)
                .or_insert(declaration);
        }
        return Some(SceneRowReference { literal, targets });
    }
    if field.text != "models" {
        return None;
    }
    let mut capture = enclosing_block(tokens, selection)?;
    if in_named_record_list(tokens, selection, "subpasses") {
        // The enclosing row belongs to a subpass list inside the actual capture.
        capture = enclosing_block(tokens, enclosing_array(tokens, capture)?)?;
    }
    let rows: BTreeSet<_> = tokens
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0].text == "SceneView3D" && pair[1].text == "{")
        .filter_map(|(index, _)| {
            let view = index + 1;
            scene_view_rows(tokens, view, "scene-captures")?
                .contains(&capture)
                .then(|| scene_view_rows(tokens, view, "model"))
                .flatten()
        })
        .flatten()
        .collect();
    (!rows.is_empty()).then(|| SceneRowReference {
        literal,
        targets: scene_row_targets(tokens, rows),
    })
}

pub(super) fn capture_model_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(capture_model_reference(tokens, cursor)?.values(source, cursor, "Scene capture model"))
}

pub(super) fn capture_model_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    capture_model_reference(tokens, cursor)?.definition(source, uri)
}

fn particle_scene_shape_scope<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let (index, literal) = tokens
        .iter()
        .enumerate()
        .find(|(_, token)| token.text.starts_with('"') && token.blocks_completion(cursor))?;
    let preceding = |index: usize| {
        let first = index.checked_sub(2)?;
        (tokens.get(first + 1)?.text == ":").then_some(first)
    };
    let direct = preceding(index).filter(|&field| {
        matches!(
            tokens[field].text,
            "emitter-scene-root" | "attractor-scene-root"
        )
    });
    let field = if let Some(field) = direct {
        field
    } else {
        preceding(enclosing_array(tokens, index)?).filter(|&field| {
            matches!(
                tokens[field].text,
                "emitter-scene-exclude" | "attractor-scene-exclude"
            )
        })?
    };
    let row = enclosing_block(tokens, field)?;
    let (property, view) = inline_particle_list(tokens, row)?;
    if (property == "particle-emitters") != tokens[field].text.starts_with("emitter-") {
        return None;
    }
    let targets = scene_row_targets(tokens, scene_view_rows(tokens, view, "model")?);
    Some(SceneRowReference { literal, targets })
}

pub(super) fn particle_scene_shape_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(particle_scene_shape_scope(tokens, cursor)?.values(
        source,
        cursor,
        "Particle sampling scene node",
    ))
}

pub(super) fn particle_scene_shape_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    particle_scene_shape_scope(tokens, cursor)?.definition(source, uri)
}

pub(super) fn model_blend_node_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(model_blend_node_reference(tokens, cursor)?.values(
        source,
        cursor,
        "Model blend scene node",
    ))
}

pub(super) fn model_blend_node_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    model_blend_node_reference(tokens, cursor)?.definition(source, uri)
}

const MODEL_BLEND_NODE_FIELDS: &[&str] = &["model-blend-end-node", "model-blend-activation-node"];

fn model_blend_node_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let (field, literal) = MODEL_BLEND_NODE_FIELDS
        .iter()
        .find_map(|property| spatial_reference_literal(tokens, cursor, property))?;
    let origin = enclosing_block(tokens, field)?;
    if tokens.get(origin.checked_sub(1)?)?.text != "Model3D" {
        return scene_node_reference(tokens, cursor, MODEL_BLEND_NODE_FIELDS, true, None);
    }
    let view = enclosing_spatial_view(tokens, origin)?;
    let parent = enclosing_block(tokens, origin)?;
    let mut targets = spatial_node_targets(tokens, view, origin, false);
    let scope = targets.iter().find_map(|(path, target)| {
        let (block, _) = spatial_declaration(tokens, (*target)?)?;
        (block == parent).then(|| path.clone())
    });
    if let Some(scope) = scope {
        let siblings: Vec<_> = targets
            .iter()
            .filter_map(|(path, target)| {
                let (prefix, name) = path.rsplit_once('/')?;
                (prefix == scope).then_some((name.to_owned(), Some((*target)?)))
            })
            .collect();
        targets.extend(siblings);
    }
    Some(SceneRowReference { literal, targets })
}

fn spatial_aim_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let (field, literal) = spatial_reference_literal(tokens, cursor, "look-at")?;
    let node = enclosing_block(tokens, field)?;
    let kind = xrack_parser::builtins::ItemKind::from_name(tokens.get(node.checked_sub(1)?)?.text)?;
    if !kind.is_spatial_visual() {
        return None;
    }
    let view = enclosing_spatial_view(tokens, node)?;
    let targets = spatial_node_targets(tokens, view, node, true);
    Some(SceneRowReference { literal, targets })
}

pub(super) fn look_at_node_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(
        spatial_aim_reference(tokens, cursor)
            .or_else(|| scene_node_reference(tokens, cursor, &["look-at"], false, None))?
            .values(source, cursor, "Scene look-at target"),
    )
}

pub(super) fn look_at_node_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    spatial_aim_reference(tokens, cursor)
        .or_else(|| scene_node_reference(tokens, cursor, &["look-at"], false, None))?
        .definition(source, uri)
}

fn path_follower_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let (field, literal) = spatial_reference_literal(tokens, cursor, "path")?;
    let node = enclosing_block(tokens, field)?;
    if tokens.get(node.checked_sub(1)?)?.text != "PathFollower3D" {
        return None;
    }
    let view = enclosing_spatial_view(tokens, node)?;
    let mut targets = spatial_node_targets(tokens, view, node, true);
    let scope = enclosing_block(tokens, node)
        .filter(|&parent| parent != view)
        .and_then(|parent| {
            targets.iter().find_map(|(name, declaration)| {
                let declaration = declaration.as_ref()?;
                let index = tokens
                    .binary_search_by_key(&declaration.range.start, |token| token.range.start)
                    .ok()?;
                (index + 3 == parent).then(|| name.clone())
            })
        });
    if let Some(scope) = scope {
        let siblings: Vec<_> = targets
            .iter()
            .filter_map(|(name, declaration)| {
                let (parent, id) = name.rsplit_once('/')?;
                (parent == scope).then(|| (id.to_owned(), *declaration))
            })
            .collect();
        targets.extend(siblings);
    }
    retain_path_nodes(tokens, &mut targets);
    Some(SceneRowReference { literal, targets })
}

fn path_query_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let (call, viewport, literal) = tokens.array_windows().enumerate().find_map(
        |(
            index,
            [
                namespace,
                dot,
                member,
                open,
                viewport,
                access,
                method,
                left,
                right,
                comma,
                literal,
            ],
        )| {
            (namespace.text == "Scene3D"
                && dot.text == "."
                && matches!(
                    member.text,
                    "path-length" | "path-position" | "path-tangent"
                )
                && open.text == "("
                && name(viewport.text)
                && access.text == "."
                && method.text == "prepared-model"
                && left.text == "("
                && right.text == ")"
                && comma.text == ","
                && literal.text.starts_with('"')
                && literal.blocks_completion(cursor))
            .then_some((index, viewport.text, literal))
        },
    )?;
    let (component, component_name) = scene_component(tokens, call)?;
    let view = if viewport == "root" {
        (tokens.get(component.checked_sub(1)?)?.text == "SceneView3D").then_some(component)?
    } else {
        scene_source_view(tokens, component_name, Some(viewport))?
    };
    let mut targets = spatial_node_targets(tokens, view, view, false);
    retain_path_nodes(tokens, &mut targets);
    Some(SceneRowReference { literal, targets })
}

fn retain_path_nodes<'a>(
    tokens: &'a [Token<'a>],
    targets: &mut BTreeMap<String, Option<&'a Token<'a>>>,
) {
    targets.retain(|_, declaration| {
        declaration.is_some_and(|id| {
            tokens
                .binary_search_by_key(&id.range.start, |token| token.range.start)
                .ok()
                .and_then(|index| tokens.get(index + 2))
                .is_some_and(|kind| kind.text == "Path3D")
        })
    });
}

pub(super) fn path_target_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(
        path_follower_reference(tokens, cursor)
            .or_else(|| path_query_reference(tokens, cursor))?
            .values(source, cursor, "3D path"),
    )
}

pub(super) fn path_target_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    path_follower_reference(tokens, cursor)
        .or_else(|| path_query_reference(tokens, cursor))?
        .definition(source, uri)
}

fn reflection_plane_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let (field, literal) = spatial_reference_literal(tokens, cursor, "reflection-plane")?;
    let row = enclosing_block(tokens, field)?;
    let captures = enclosing_array(tokens, row)?;
    let [property, assign] = tokens.get(captures.checked_sub(2)?..captures)? else {
        return None;
    };
    if property.text != "scene-captures" || !matches!(assign.text, ":" | "<-") {
        return None;
    }
    let view = enclosing_block(tokens, captures)?;
    if tokens.get(view.checked_sub(1)?)?.text != "SceneView3D" {
        return None;
    }
    let mut targets = spatial_node_targets(tokens, view, view, false);
    targets.retain(|_, declaration| {
        declaration.is_some_and(|id| {
            tokens
                .binary_search_by_key(&id.range.start, |token| token.range.start)
                .ok()
                .and_then(|index| tokens.get(index + 2))
                .is_some_and(|kind| kind.text == "PlanarReflection3D")
        })
    });
    Some(SceneRowReference { literal, targets })
}

pub(super) fn reflection_plane_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(reflection_plane_reference(tokens, cursor)?.values(source, cursor, "Planar reflection"))
}

pub(super) fn reflection_plane_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    reflection_plane_reference(tokens, cursor)?.definition(source, uri)
}

fn decal_target_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let (field, literal) = spatial_reference_literal(tokens, cursor, "decal-target")?;
    let node = enclosing_block(tokens, field)?;
    if tokens.get(node.checked_sub(1)?)?.text != "Decal3D" {
        return None;
    }
    let view = enclosing_spatial_view(tokens, node)?;
    let mut targets = spatial_node_targets(tokens, view, node, true);
    targets.retain(|_, declaration| {
        declaration.is_some_and(|id| {
            tokens
                .binary_search_by_key(&id.range.start, |token| token.range.start)
                .ok()
                .and_then(|index| tokens.get(index + 2))
                .is_some_and(|kind| matches!(kind.text, "Model3D" | "Path3D"))
        })
    });
    if let Some(rows) = scene_view_rows(tokens, view, "model") {
        for (id, source) in scene_row_targets(tokens, rows) {
            targets
                .entry(id)
                .and_modify(|target| *target = None)
                .or_insert(source);
        }
    }
    Some(SceneRowReference { literal, targets })
}

pub(super) fn decal_target_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(decal_target_reference(tokens, cursor)?.values(source, cursor, "Decal receiver"))
}

pub(super) fn decal_target_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    decal_target_reference(tokens, cursor)?.definition(source, uri)
}

fn spatial_skin_joint_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<SceneRowReference<'a>> {
    let (field, literal) = spatial_reference_literal(tokens, cursor, "node")?;
    let row = enclosing_block(tokens, field)?;
    let list = enclosing_array(tokens, row)?;
    let [property, colon] = tokens.get(list.checked_sub(2)?..list)? else {
        return None;
    };
    if property.text != "skin-joints" || !matches!(colon.text, ":" | "<-") {
        return None;
    }
    let model = enclosing_block(tokens, list)?;
    if tokens.get(model.checked_sub(1)?)?.text != "Model3D" {
        return None;
    }
    let view = enclosing_spatial_view(tokens, model)?;
    let targets = spatial_node_targets(tokens, view, model, false);
    Some(SceneRowReference { literal, targets })
}

fn spatial_reference_literal<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
    property: &str,
) -> Option<(usize, &'a Token<'a>)> {
    tokens
        .array_windows()
        .enumerate()
        .find_map(|(index, [field, colon, literal])| {
            (field.text == property
                && matches!(colon.text, ":" | "<-")
                && literal.text.starts_with('"')
                && literal.blocks_completion(cursor))
            .then_some((index, literal))
        })
}

fn enclosing_spatial_view(tokens: &[Token<'_>], mut scope: usize) -> Option<usize> {
    loop {
        scope = enclosing_block(tokens, scope)?;
        if tokens.get(scope.checked_sub(1)?)?.text == "SceneView3D" {
            return Some(scope);
        }
    }
}

fn spatial_node_targets<'a>(
    tokens: &'a [Token<'a>],
    view: usize,
    origin: usize,
    exclude_descendants: bool,
) -> BTreeMap<String, Option<&'a Token<'a>>> {
    use xrack_parser::builtins::ItemKind;
    let mut ambiguous = BTreeSet::new();
    let mut targets = BTreeMap::new();
    let mut pending = vec![(view, String::new())];
    while let Some((parent, path)) = pending.pop() {
        let mut at = parent + 1;
        while let Some(token) = tokens.get(at) {
            if token.text == "}" {
                break;
            }
            if let Some([id, separator, kind, open]) = tokens.get(at..at + 4)
                && name(id.text)
                && separator.text == ":="
                && open.text == "{"
                && ItemKind::from_name(kind.text).is_some_and(|kind| {
                    kind.is_spatial()
                        && !matches!(kind, ItemKind::CollisionShape3D | ItemKind::PhysicsJoint3D)
                })
            {
                let key = if path.is_empty() {
                    id.text.to_owned()
                } else {
                    format!("{path}/{}", id.text)
                };
                targets
                    .entry(key.clone())
                    .and_modify(|target| {
                        *target = None;
                        ambiguous.insert(key.clone());
                    })
                    .or_insert((at + 3 != origin).then_some(id));
                if !exclude_descendants || at + 3 != origin {
                    pending.push((at + 3, key));
                }
                at += 3;
            }
            if matches!(tokens[at].text, "{" | "[" | "(") {
                let Some(end) = delimited_expression_end(tokens, at) else {
                    break;
                };
                at = end;
            } else {
                at += 1;
            }
        }
    }
    targets.retain(|path, _| {
        path.match_indices('/')
            .all(|(end, _)| !ambiguous.contains(&path[..end]))
    });
    targets
}

pub(super) fn skin_joint_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(
        spatial_skin_joint_reference(tokens, cursor)
            .or_else(|| scene_node_reference(tokens, cursor, &["node"], true, Some("skin-joints")))?
            .values(source, cursor, "Scene skin joint"),
    )
}

pub(super) fn skin_joint_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    spatial_skin_joint_reference(tokens, cursor)
        .or_else(|| scene_node_reference(tokens, cursor, &["node"], true, Some("skin-joints")))?
        .definition(source, uri)
}

struct SceneLightScope<'a> {
    literal: &'a Token<'a>,
    nodes: BTreeMap<String, Option<Range<usize>>>,
}

fn scene_light_scope<'a>(tokens: &'a [Token<'a>], cursor: usize) -> Option<SceneLightScope<'a>> {
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (field.text == "scope"
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let row = enclosing_block(tokens, field)?;
    if tokens.get(row.checked_sub(1)?)?.text == "Light3D" {
        let view = enclosing_spatial_view(tokens, row)?;
        let nodes = spatial_node_targets(tokens, view, view, false)
            .into_iter()
            .map(|(name, id)| (name, id.map(|token| token.range.clone())))
            .collect();
        return Some(SceneLightScope { literal, nodes });
    }
    let list = enclosing_array(tokens, row)?;
    let [property, colon] = tokens.get(list.checked_sub(2)?..list)? else {
        return None;
    };
    let view = enclosing_block(tokens, list)?;
    if property.text != "lights"
        || !matches!(colon.text, ":" | "<-")
        || tokens.get(view.checked_sub(1)?)?.text != "SceneView3D"
    {
        return None;
    }
    let rows = scene_view_rows(tokens, view, "model").unwrap_or_default();
    let mut names = BTreeMap::new();
    for row in rows {
        let Some(id) = scene_row_field(tokens, row, "id").filter(|id| id.quoted()) else {
            continue;
        };
        let Ok(label) = serde_json::from_str::<String>(id.text) else {
            continue;
        };
        if label.is_empty()
            || scene_row_string(tokens, row, "lod-of").is_some_and(|id| !id.is_empty())
        {
            continue;
        }
        names
            .entry(label)
            .and_modify(|id| *id = None)
            .or_insert(Some(id.range.start + 1..id.range.end - 1));
    }
    Some(SceneLightScope {
        literal,
        nodes: names,
    })
}

pub(super) fn scene_light_scope_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    let SceneLightScope { literal, nodes } = scene_light_scope(tokens, cursor)?;
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    Some(
        nodes
            .into_iter()
            .filter(|(name, id)| id.is_some() && name.starts_with(prefix))
            .map(|(name, _)| {
                let replacement = json!(name).to_string();
                json!({
                    "label": name, "kind": 12, "detail": "Light scope root node",
                    "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]},
                })
            })
            .collect(),
    )
}

pub(super) fn scene_light_scope_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    let SceneLightScope { literal, nodes } = scene_light_scope(tokens, cursor)?;
    let target: String = serde_json::from_str(literal.text).ok()?;
    let id = nodes.get(&target)?.as_ref()?;
    Some(json!({"uri": uri, "range": source.range(id.start, id.end)}))
}

fn geometry_mesh_slots(tokens: &[Token<'_>], row: usize) -> Option<BTreeMap<String, String>> {
    let value = literal_field_value(tokens, row, "geometry")?;
    let geometry = value + 1;
    if tokens.get(geometry)?.text != "{" {
        return None;
    }
    if literal_field_value(tokens, geometry, "vertices").is_none() {
        let shape = tokens.get(literal_field_value(tokens, geometry, "shape")?)?;
        if !matches!(shape.text, "\"text\"" | "\"path\"") {
            return None;
        }
        return Some(BTreeMap::from([
            ("front".into(), "Front face of the extruded outline".into()),
            ("back".into(), "Back face of the extruded outline".into()),
            ("side".into(), "Walls of the extruded outline".into()),
        ]));
    }
    let mut slots = BTreeMap::from([(
        "surface".into(),
        "Material for unassigned primitives".into(),
    )]);
    if let Some(subsets) = literal_field_value(tokens, geometry, "subsets")
        && tokens.get(subsets)?.text == "["
    {
        let mut depth = 0usize;
        for (index, token) in tokens.iter().enumerate().skip(subsets + 1) {
            if !token.code() {
                continue;
            }
            match token.text {
                "]" if depth == 0 => break,
                "{" if depth == 0 => {
                    depth += 1;
                    if let Some(name) = literal_field_value(tokens, index, "name")
                        .and_then(|at| tokens.get(at))
                        .filter(|name| name.quoted())
                        .and_then(|name| serde_json::from_str::<String>(name.text).ok())
                        .filter(|name| !name.is_empty())
                    {
                        let selector = if name.starts_with('#') || name.starts_with("name:") {
                            format!("name:{name}")
                        } else {
                            name
                        };
                        slots.insert(selector, "Authored mesh subset".into());
                    }
                }
                "{" | "[" | "(" => depth += 1,
                "}" | "]" | ")" => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    Some(slots)
}

pub(super) fn scene_material_slot_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: Option<&Workspace<'_>>,
) -> Option<Vec<Value>> {
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (field.text == "slot"
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let style = enclosing_block(tokens, field)?;
    let palette = enclosing_block(tokens, style)?;
    let mut binding = tokens[..palette].iter().rev().filter(|token| token.code());
    binding.next()?;
    if !matches!(binding.next()?.text, ":" | "<-") || binding.next()?.text != "material-slots" {
        return None;
    }
    let row = enclosing_block(tokens, palette)?;
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let slots = if let Some(slots) = geometry_mesh_slots(tokens, row) {
        slots
    } else {
        let mut slots = BTreeMap::new();
        match scene_row_mesh(tokens, row)? {
            RowMesh::Primitive(key) => {
                for (index, &name) in xrack_parser::builtins::scene_primitive_slots(&key)?
                    .iter()
                    .enumerate()
                {
                    slots.insert(format!("#{index}"), "Built-in material slot".to_owned());
                    if !name.is_empty() {
                        slots.insert(name.to_owned(), format!("Built-in material #{index}"));
                    }
                }
            }
            RowMesh::Asset(asset)
                if matches_asset_extension(Path::new(&asset), &[OBJ_EXTENSION]) =>
            {
                for (selector, name) in obj_metadata(&asset, workspace?)?.slots() {
                    slots.insert(selector.into_owned(), "OBJ material slot".into());
                    if let Some(name) = name {
                        let selector = if name.starts_with('#') || name.starts_with("name:") {
                            format!("name:{name}")
                        } else {
                            name.to_owned()
                        };
                        slots.insert(selector, "OBJ material slot".into());
                    }
                }
            }
            RowMesh::Asset(asset) => {
                let metadata = scene_metadata(&asset, workspace?)?;
                for index in 0..metadata.material_count() {
                    let name = metadata.material_name(index);
                    let detail = name.map_or_else(
                        || "glTF material index".into(),
                        |name| format!("glTF material {name}"),
                    );
                    slots.insert(format!("#{index}"), detail);
                    if let Some(name) = name {
                        let selector = if name.starts_with('#') || name.starts_with("name:") {
                            format!("name:{name}")
                        } else {
                            name.to_owned()
                        };
                        slots
                            .entry(selector)
                            .or_insert_with(|| format!("glTF material #{index}"));
                    }
                }
                if metadata.uses_default_material() {
                    slots.insert("#default".into(), "glTF implicit material".into());
                }
            }
        }
        slots
    };
    Some(
        slots
            .into_iter()
            .filter(|(name, _)| name.starts_with(prefix))
            .map(|(name, detail)| {
                let escaped = json!(name).to_string();
                json!({"label": name, "kind": 12, "detail": detail,
            "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
            })
            .collect(),
    )
}

fn shader_capture_view(tokens: &[Token<'_>], mut open: usize) -> Option<usize> {
    loop {
        open = enclosing_block(tokens, open)?;
        if tokens.get(open.checked_sub(1)?)?.text == "SceneView3D" {
            return Some(open);
        }
        let mut header = tokens[..open]
            .iter()
            .rev()
            .filter(|token| token.code())
            .take_while(|token| !matches!(token.text, "{" | "}" | ";"));
        if header.any(|token| token.text == "component") {
            break;
        }
    }
    // A component property can supply a material without an enclosing view.
    // Offer targets when the component has one unambiguous declaration site.
    let mut depth = 1;
    let mut view = None;
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(open + 1)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" => {
                depth += 1;
                if tokens[index - 1].text == "SceneView3D"
                    && literal_field_value(tokens, index, "scene-captures").is_some()
                {
                    if view.is_some() {
                        return None;
                    }
                    view = Some(index);
                }
            }
            "}" => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    view
}

fn capture_output_declarations<'a>(
    tokens: &'a [Token<'a>],
    field: usize,
) -> Option<Vec<&'a Token<'a>>> {
    if in_named_record_list(tokens, field, "target-blends") {
        let row = enclosing_block(tokens, field)?;
        let state = enclosing_block(tokens, enclosing_array(tokens, row)?)?;
        let mut names = BTreeSet::new();
        return Some(
            tokens
                .windows(2)
                .enumerate()
                .filter_map(|(i, pair)| {
                    (pair[0].text == "SceneView3D" && pair[1].text == "{").then_some(i + 1)
                })
                .flat_map(|view| {
                    scene_view_rows(tokens, view, "scene-captures")
                        .unwrap_or_default()
                        .into_iter()
                        .filter(move |&capture| {
                            capture_pipeline_record(tokens, view, capture) == Some(state)
                                || scene_view_rows(tokens, capture, "subpasses")
                                    .into_iter()
                                    .flatten()
                                    .any(|pass| {
                                        capture_pipeline_record(tokens, view, pass) == Some(state)
                                    })
                        })
                })
                .flat_map(|capture| named_output_tokens(tokens, capture))
                .filter(|name| names.insert(name.range.start))
                .collect(),
        );
    }
    if !in_shader_texture_inputs(tokens, field) {
        return None;
    }
    let input = enclosing_block(tokens, field)?;
    let capture = scene_row_string(tokens, input, "capture")?;
    if let Some((producer, capture, output)) = published_capture_path(&capture) {
        let row = published_capture_row(tokens, tokens[field].range.start, producer, capture)?;
        return Some(
            named_attachment_tokens(tokens, row, None)
                .filter(|name| {
                    serde_json::from_str::<String>(name.text).is_ok_and(|name| name == output)
                })
                .collect(),
        );
    }
    let view = shader_capture_view(tokens, input)?;
    let row = named_capture_row(tokens, view, &capture)?;
    Some(named_attachment_tokens(tokens, row, None).collect())
}

fn capture_constant_context<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(usize, &'a Token<'a>)> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let field = end.checked_sub(3)?;
    let [name, colon, literal] = tokens.get(field..end)? else {
        return None;
    };
    if name.text != "name"
        || !matches!(colon.text, ":" | "<-")
        || !literal.text.starts_with('"')
        || !literal.blocks_completion(cursor)
        || !in_named_record_list(tokens, field, "shader-constants")
    {
        return None;
    }
    let stage = enclosing_block(
        tokens,
        enclosing_array(tokens, enclosing_block(tokens, field)?)?,
    )?;
    Some((stage, literal))
}

fn capture_override_locations(
    tokens: &[Token<'_>],
    stage: usize,
    workspace: &Workspace<'_>,
) -> Vec<(String, PathBuf, Range<usize>)> {
    let mut owners = vec![stage];
    if let Some(list) = enclosing_array(tokens, stage)
        && list
            .checked_sub(2)
            .and_then(|index| tokens.get(index))
            .is_some_and(|field| field.text == "subpasses")
        && let Some(parent) = enclosing_block(tokens, list)
    {
        owners.push(parent);
    }
    let view = shader_capture_view(tokens, stage);
    let shaders = owners.into_iter().flat_map(|owner| {
        let augment = literal_field_value(tokens, owner, "augment-shader");
        let material =
            capture_record_field(tokens, view.unwrap_or(owner), owner, "override-material")
                .and_then(|record| literal_field_value(tokens, record, "material-shader"));
        augment.into_iter().chain(material)
    });
    let model_shaders = view.into_iter().flat_map(|view| {
        let end = delimited_expression_end(tokens, view).unwrap_or(tokens.len());
        let nodes =
            tokens[view + 1..end]
                .windows(2)
                .enumerate()
                .filter_map(move |(index, pair)| {
                    let open = view + index + 2;
                    (pair[0].text == "Model3D"
                        && pair[1].text == "{"
                        && enclosing_spatial_view(tokens, open) == Some(view))
                    .then_some(open)
                });
        scene_view_rows(tokens, view, "model")
            .unwrap_or_default()
            .into_iter()
            .chain(nodes)
            .filter_map(move |row| capture_record_field(tokens, view, row, "material"))
            .filter_map(|material| literal_field_value(tokens, material, "material-shader"))
    });
    let paths: BTreeSet<_> = shaders
        .chain(model_shaders)
        .filter_map(|asset| {
            let [function, open, literal] = tokens.get(asset..asset + 3)? else {
                return None;
            };
            if function.text != "@material-shader-url" || open.text != "(" {
                return None;
            }
            let name = serde_json::from_str::<String>(literal.text).ok()?;
            Some(normalize(&workspace.entry.parent()?.join(name)))
        })
        .collect();
    paths
        .into_iter()
        .flat_map(|path| {
            let Some(shader) = workspace.load(&path) else {
                return Vec::new();
            };
            let tokens = editor_tokens::scan(&shader);
            tokens
                .windows(2)
                .filter_map(|pair| {
                    (pair[0].text == "override" && name(pair[1].text))
                        .then(|| (pair[1].text.to_owned(), path.clone(), pair[1].range.clone()))
                })
                .collect()
        })
        .collect()
}

pub(super) fn capture_constant_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let (stage, literal) = capture_constant_context(tokens, cursor)?;
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let names: BTreeSet<_> = capture_override_locations(tokens, stage, workspace)
        .into_iter()
        .map(|(name, _, _)| name)
        .filter(|name| name.starts_with(prefix))
        .collect();
    Some(
        names
            .into_iter()
            .map(|name| {
                json!({"label": name, "kind": 21, "detail": "WGSL pipeline override",
        "textEdit": {"range": range, "newText": name}})
            })
            .collect(),
    )
}

pub(super) fn capture_constant_definition(
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Value> {
    let (stage, literal) = capture_constant_context(tokens, cursor)?;
    let name = serde_json::from_str::<String>(literal.text).ok()?;
    let mut targets: Vec<_> = capture_override_locations(tokens, stage, workspace).into_iter()
        .filter(|(candidate, _, _)| *candidate == name)
        .filter_map(|(_, path, range)| {
            let text = workspace.load(&path)?;
            Some(json!({"uri": workspace.uri(&path)?, "range": Source::new(&text).range(range.start, range.end)}))
        }).collect();
    if targets.len() > 1 {
        Some(json!(targets))
    } else {
        targets.pop()
    }
}

fn capture_pipeline_record(tokens: &[Token<'_>], view: usize, row: usize) -> Option<usize> {
    capture_record_field(tokens, view, row, "pipeline-state")
}

fn capture_record_field(
    tokens: &[Token<'_>],
    view: usize,
    row: usize,
    field: &str,
) -> Option<usize> {
    let mut value = literal_field_value(tokens, row, field)?;
    let mut visited = BTreeSet::new();
    while visited.insert(value) {
        if tokens.get(value + 1)?.text == "{" {
            return Some(value + 1);
        }
        let [root, dot, field] = tokens.get(value..value + 3)? else {
            return None;
        };
        if root.text != "root" || dot.text != "." {
            return None;
        }
        value = component_scene_field(tokens, view, field.text)?;
    }
    None
}

fn named_output_tokens<'a>(
    tokens: &'a [Token<'a>],
    row: usize,
) -> impl Iterator<Item = &'a Token<'a>> {
    scene_view_rows(tokens, row, "color-attachments")
        .unwrap_or_default()
        .into_iter()
        .flat_map(|row| attachment_name_tokens(tokens, row, "name"))
}

fn attachment_name_tokens<'a>(
    tokens: &'a [Token<'a>],
    row: usize,
    field: &str,
) -> impl Iterator<Item = &'a Token<'a>> {
    let mut pending: Vec<_> = literal_field_value(tokens, row, field)
        .into_iter()
        .collect();
    let mut names = Vec::new();
    while let Some(value) = pending.pop() {
        if let Some(token) = tokens
            .get(value)
            .filter(|token| token.quoted() && token.text.len() > 2)
        {
            names.push(token);
        } else if let Some((left, right)) = scene_conditional_arms(tokens, value) {
            pending.extend([right, left]);
        }
    }
    names.into_iter()
}

fn named_attachment_tokens<'a>(
    tokens: &'a [Token<'a>],
    row: usize,
    expected: Option<&str>,
) -> impl Iterator<Item = &'a Token<'a>> {
    let colors = scene_view_rows(tokens, row, "color-attachments")
        .into_iter()
        .flatten()
        .filter(move |&output| {
            expected.is_none()
                || expected == Some("color")
                    && scene_row_field(tokens, output, "main")
                        .is_some_and(|main| main.text == "true")
        })
        .flat_map(|output| attachment_name_tokens(tokens, output, "name"));
    let depth_stencil = capture_record_field(tokens, row, row, "depth-stencil-attachment")
        .into_iter()
        .flat_map(move |record| {
            [("depth-name", "depth"), ("stencil-name", "stencil")]
                .into_iter()
                .filter(move |&(_, attachment)| {
                    expected.map_or(attachment != "stencil", |expected| expected == attachment)
                })
                .flat_map(move |(name, _)| attachment_name_tokens(tokens, record, name))
        });
    colors.chain(depth_stencil)
}

fn named_capture_row(tokens: &[Token<'_>], view: usize, capture: &str) -> Option<usize> {
    scene_view_rows(tokens, view, "scene-captures")?
        .into_iter()
        .rev()
        .find(|&row| {
            scene_row_string(tokens, row, "name").as_deref() == Some(capture)
                && scene_row_field(tokens, row, "enabled").is_none_or(|value| value.text != "false")
        })
}

fn capture_input_attachment(field: &str) -> Option<&'static str> {
    match field {
        "scene-color-capture" | "color-source" => Some("color"),
        "scene-depth-capture" | "depth-source" => Some("depth"),
        "stencil-source" => Some("stencil"),
        _ => None,
    }
}

fn published_capture_path(reference: &str) -> Option<(&str, &str, &str)> {
    let (path, output) = reference
        .strip_prefix(xrack_parser::builtins::CAPTURE_TEXTURE_PREFIX)?
        .rsplit_once('/')?;
    let (producer, capture) = path.rsplit_once('/')?;
    Some((producer, capture, output))
}

fn published_capture_row(
    tokens: &[Token<'_>],
    origin: usize,
    producer: &str,
    capture: &str,
) -> Option<usize> {
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, tokens.last()?.range.end);
    let component = index.component(index.scope_at(origin))?;
    let mut views = tokens.windows(3).enumerate().filter_map(|(field, prefix)| {
        let [key, colon, value] = prefix else {
            return None;
        };
        if key.text != "texture-source"
            || !matches!(colon.text, ":" | "<-")
            || !serde_json::from_str::<String>(value.text).is_ok_and(|name| name == producer)
        {
            return None;
        }
        let scope = index.scope_at(key.range.start);
        (index.component(scope) == Some(component)
            && matches!(
                index.scopes[scope].role,
                Role::Element {
                    kind: "SceneView3D",
                    ..
                }
            ))
        .then(|| enclosing_block(tokens, field))?
    });
    let view = views.next()?;
    if views.next().is_some() {
        return None;
    }
    named_capture_row(tokens, view, capture)
}

pub(super) fn published_capture_output_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    let (field_index, field, literal) = scene_item_texture_literal(tokens, cursor)?;
    if !literal.quoted() || cursor <= literal.range.start + literal.text.rfind('/')? {
        return None;
    }
    let reference = serde_json::from_str::<String>(literal.text).ok()?;
    let expected = capture_input_attachment(field.text);
    let (row, output) =
        if let Some((producer, capture, output)) = published_capture_path(&reference) {
            (
                published_capture_row(tokens, literal.range.start, producer, capture)?,
                output,
            )
        } else {
            let _ = expected?;
            let (capture, output) = reference.rsplit_once('/')?;
            let input = enclosing_block(tokens, field_index)?;
            let view = if field.text.starts_with("scene-") {
                input
            } else {
                shader_capture_view(tokens, input)?
            };
            (named_capture_row(tokens, view, capture)?, output)
        };
    let declaration = named_attachment_tokens(tokens, row, expected)
        .find(|name| serde_json::from_str::<String>(name.text).is_ok_and(|name| name == output))?;
    Some(
        json!({"uri": uri, "range": source.range(declaration.range.start + 1, declaration.range.end - 1)}),
    )
}

pub(super) fn capture_output_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let field = end.checked_sub(3)?;
    let [name, colon, literal] = tokens.get(field..end)? else {
        return None;
    };
    if name.text != "attachment"
        || !matches!(colon.text, ":" | "<-")
        || !literal.quoted()
        || !literal.blocks_completion(cursor)
    {
        return None;
    }
    let output = serde_json::from_str::<String>(literal.text).ok()?;
    let mut targets: Vec<_> = capture_output_declarations(tokens, field)?
        .into_iter()
        .filter(|name| {
            serde_json::from_str::<String>(name.text).is_ok_and(|value| value == output)
        })
        .map(|declaration| json!({"uri": uri, "range": source.range(declaration.range.start + 1, declaration.range.end - 1)}))
        .collect();
    if targets.len() > 1 {
        Some(json!(targets))
    } else {
        targets.pop()
    }
}

fn scene_capture_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    view: usize,
    literal: &Token<'_>,
    cursor: usize,
    exclude_row: Option<usize>,
) -> Option<Vec<Value>> {
    if tokens.get(view.checked_sub(1)?)?.text != "SceneView3D" {
        return None;
    }
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let names: BTreeSet<_> = literal_scene_rows(tokens, view, "scene-captures")
        .into_iter()
        .filter(|&row| {
            exclude_row != Some(row)
                && scene_row_field(tokens, row, "enabled").is_none_or(|value| value.text != "false")
        })
        .filter_map(|row| scene_row_string(tokens, row, "name"))
        .filter(|name| !name.is_empty() && name.starts_with(prefix))
        .collect();
    Some(
        names
            .into_iter()
            .map(|name| {
                let escaped = json!(name).to_string();
                json!({"label": name, "kind": 12, "detail": "Named scene capture",
            "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
            })
            .collect(),
    )
}

fn input_capture_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(usize, &'a Token<'a>)> {
    let index = tokens
        .partition_point(|token| token.range.start < cursor)
        .checked_sub(1)?;
    let literal = tokens.get(index)?;
    if !literal.text.starts_with('"') || !literal.blocks_completion(cursor) {
        return None;
    }
    let view = enclosing_block(tokens, index)?;
    if tokens.get(view.checked_sub(1)?)?.text != "SceneView3D" {
        return None;
    }
    let value = literal_field_value(tokens, view, "input-capture")?;
    (!tokens
        .get(value..index)?
        .iter()
        .any(|token| token.text == ";"))
    .then_some((view, literal))
}

fn augment_capture_context(tokens: &[Token<'_>], field: usize) -> Option<(usize, usize)> {
    let textures = enclosing_array(tokens, enclosing_block(tokens, field)?)?;
    let [name, colon] = tokens.get(textures.checked_sub(2)?..textures)? else {
        return None;
    };
    if name.text != "augment-textures" || !matches!(colon.text, ":" | "<-") {
        return None;
    }
    let mut capture = enclosing_block(tokens, textures)?;
    if in_named_record_list(tokens, textures, "subpasses") {
        capture = enclosing_block(tokens, enclosing_array(tokens, capture)?)?;
    }
    let captures = enclosing_array(tokens, capture)?;
    let [name, colon] = tokens.get(captures.checked_sub(2)?..captures)? else {
        return None;
    };
    if name.text != "scene-captures" || !matches!(colon.text, ":" | "<-") {
        return None;
    }
    Some((enclosing_block(tokens, captures)?, capture))
}

fn augment_capture_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(usize, &'a Token<'a>)> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let field = end.checked_sub(3)?;
    let [name, colon, literal] = tokens.get(field..end)? else {
        return None;
    };
    if name.text != "capture"
        || !matches!(colon.text, ":" | "<-")
        || !literal.quoted()
        || !literal.blocks_completion(cursor)
    {
        return None;
    }
    let (view, _) = augment_capture_context(tokens, field)?;
    Some((view, literal))
}

pub(super) fn input_capture_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    let (view, literal) = input_capture_reference(tokens, cursor)
        .or_else(|| augment_capture_reference(tokens, cursor))?;
    let name = serde_json::from_str::<String>(literal.text).ok()?;
    let declaration = literal_scene_rows(tokens, view, "scene-captures")
        .into_iter()
        .rev()
        .filter(|&row| {
            scene_row_field(tokens, row, "enabled").is_none_or(|field| field.text != "false")
        })
        .filter_map(|row| scene_row_field(tokens, row, "name"))
        .find(|field| {
            serde_json::from_str::<String>(field.text).is_ok_and(|value| value == name)
        })?;
    Some(
        json!({"uri": uri, "range": source.range(declaration.range.start + 1, declaration.range.end - 1)}),
    )
}

pub(super) fn scene_effect_buffer_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    if let Some((view, literal)) = input_capture_reference(tokens, cursor) {
        return scene_capture_values(source, tokens, view, literal, cursor, None);
    }
    let (field, kind, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (matches!(
            field.text,
            "input"
                | "name"
                | "capture"
                | "scene-color-capture"
                | "scene-depth-capture"
                | "color-source"
                | "depth-source"
                | "stencil-source"
        ) && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, field.text, literal))
    })?;
    let row = enclosing_block(tokens, field)?;
    if matches!(kind, "scene-color-capture" | "scene-depth-capture") {
        return scene_capture_values(source, tokens, row, literal, cursor, None);
    }
    let previous_frame = kind == "name"
        && scene_row_field(tokens, row, "previous-frame").is_some_and(|value| value.text == "true");
    let binding_array = |list: usize, property| {
        list.checked_sub(2).is_some_and(|start| {
            tokens[start].text == property && matches!(tokens[start + 1].text, ":" | "<-")
        })
    };
    if matches!(kind, "color-source" | "depth-source" | "stencil-source") {
        let captures = enclosing_array(tokens, row)?;
        if !binding_array(captures, "scene-captures") {
            return None;
        }
        let view = enclosing_block(tokens, captures)?;
        return scene_capture_values(source, tokens, view, literal, cursor, Some(row));
    }
    if kind == "capture"
        && let Some(textures) = enclosing_array(tokens, row)
        && binding_array(textures, "shader-textures")
    {
        let view = shader_capture_view(tokens, textures)?;
        return scene_capture_values(source, tokens, view, literal, cursor, None);
    }
    if kind == "capture"
        && let Some(textures) = enclosing_array(tokens, row)
        && binding_array(textures, "augment-textures")
    {
        let (view, capture) = augment_capture_context(tokens, field)?;
        return scene_capture_values(source, tokens, view, literal, cursor, Some(capture));
    }
    let pass = if kind != "input" {
        let buffers = enclosing_array(tokens, row)?;
        if !binding_array(buffers, "buffers") {
            return None;
        }
        enclosing_block(tokens, buffers)?
    } else {
        row
    };
    let list = enclosing_array(tokens, pass)?;
    let (view, own_capture) = if binding_array(list, "scene-effects") {
        (enclosing_block(tokens, list)?, None)
    } else if binding_array(list, "effects") {
        let capture = enclosing_block(tokens, list)?;
        let captures = enclosing_array(tokens, capture)?;
        if !binding_array(captures, "scene-captures") {
            return None;
        }
        (enclosing_block(tokens, captures)?, Some(capture))
    } else {
        return None;
    };
    if kind == "capture" {
        let reads_color =
            scene_row_string(tokens, row, "attachment").is_none_or(|name| name == "color");
        return scene_capture_values(
            source,
            tokens,
            view,
            literal,
            cursor,
            own_capture.filter(|_| reads_color),
        );
    }
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let mut depth = 0;
    let mut names = BTreeSet::new();
    let end = if previous_frame { tokens.len() } else { pass };
    for (offset, token) in tokens[list + 1..end]
        .iter()
        .enumerate()
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" => {
                let output = list + 1 + offset;
                if depth == 0
                    && (!previous_frame
                        || scene_row_field(tokens, output, "history")
                            .is_some_and(|value| value.text == "true"))
                    && let Some(name) = scene_row_string(tokens, output, "output")
                    && !name.is_empty()
                    && name.starts_with(prefix)
                {
                    names.insert(name);
                }
                depth += 1;
            }
            "[" | "(" => depth += 1,
            "]" | "}" | ")" if depth == 0 => break,
            "]" | "}" | ")" => depth -= 1,
            _ => {}
        }
    }
    Some(
        names
            .into_iter()
            .map(|name| {
                let escaped = json!(name).to_string();
                let detail = if previous_frame {
                    "Previous frame scene effect buffer"
                } else {
                    "Earlier scene effect buffer"
                };
                json!({"label": name, "kind": 12, "detail": detail,
            "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
            })
            .collect(),
    )
}

fn scene_item_texture_literal<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(usize, &'a Token<'a>, &'a Token<'a>)> {
    tokens
        .windows(3)
        .enumerate()
        .find_map(|(index, window)| {
            let [field, colon, literal] = window else {
                return None;
            };
            ((matches!(
                field.text,
                "base-item"
                    | "specular-reflection-item"
                    | "scene-color-capture"
                    | "scene-depth-capture"
                    | "color-source"
                    | "depth-source"
                    | "stencil-source"
            ) || field.text == "texture-input"
                || field.text == "source"
                    && enclosing_block(tokens, index)
                        .and_then(|block| tokens.get(block.checked_sub(3)?..block))
                        .is_some_and(|prefix| {
                            matches!(prefix[0].text, "base-item" | "specular-reflection-item")
                                && matches!(prefix[1].text, ":" | "<-")
                        })
                || (field.text == "item"
                    || field.text == "capture"
                        && literal.text.strip_prefix('"').is_some_and(|text| {
                            text.starts_with(xrack_parser::builtins::CAPTURE_TEXTURE_PREFIX)
                        }))
                    && in_shader_texture_inputs(tokens, index))
                && matches!(colon.text, ":" | "<-")
                && literal.text.starts_with('"')
                && literal.blocks_completion(cursor))
            .then_some((index, field, literal))
        })
        .or_else(|| {
            let (literal_index, literal) = tokens.iter().enumerate().find(|(_, token)| {
                token.text.starts_with('"') && token.blocks_completion(cursor)
            })?;
            let list = enclosing_array(tokens, literal_index)?;
            let field_index = list.checked_sub(2)?;
            let [field, operator] = tokens.get(field_index..list)? else {
                return None;
            };
            (field.text == "texture-inputs" && matches!(operator.text, ":" | "<-")).then_some((
                field_index,
                field,
                literal,
            ))
        })
}

pub(super) fn scene_item_texture_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    text_len: usize,
) -> Option<Vec<Value>> {
    let (field_index, field, literal) = scene_item_texture_literal(tokens, cursor)?;
    let attachment = capture_input_attachment(field.text);
    let consumer = if attachment.is_some() {
        let row = enclosing_block(tokens, field_index)?;
        let view = if matches!(
            field.text,
            "color-source" | "depth-source" | "stencil-source"
        ) {
            let array = enclosing_array(tokens, row)?;
            let [property, operator] = tokens.get(array.checked_sub(2)?..array)? else {
                return None;
            };
            if property.text != "scene-captures" || !matches!(operator.text, ":" | "<-") {
                return None;
            }
            enclosing_block(tokens, array)?
        } else {
            row
        };
        if tokens.get(view.checked_sub(1)?)?.text != "SceneView3D" {
            return None;
        }
        Some(view)
    } else {
        None
    };
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, text_len);
    let role = &index.scopes[index.scope_at(cursor)].role;
    if field.text == "texture-input"
        && !matches!(
            role,
            Role::Element {
                kind: "Image" | "CustomRender",
                ..
            }
        )
        || field.text == "texture-inputs"
            && !matches!(
                role,
                Role::Element {
                    kind: "CustomRender",
                    ..
                }
            )
    {
        return None;
    }
    let component = index.component(index.scope_at(cursor))?;
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let capture_prefix = xrack_parser::builtins::CAPTURE_TEXTURE_PREFIX;
    if let Some(path) = prefix.strip_prefix(capture_prefix) {
        let mut choices = BTreeMap::<String, &str>::new();
        for (field_index, window) in tokens.windows(3).enumerate() {
            let [field, colon, value] = window else {
                continue;
            };
            if field.text != "texture-source"
                || !matches!(colon.text, ":" | "<-")
                || !value.quoted()
            {
                continue;
            }
            let scope = index.scope_at(field.range.start);
            if index.component(scope) != Some(component)
                || !matches!(
                    index.scopes[scope].role,
                    Role::Element {
                        kind: "SceneView3D",
                        ..
                    }
                )
            {
                continue;
            }
            let (Ok(producer), Some(view)) = (
                serde_json::from_str::<String>(value.text),
                enclosing_block(tokens, field_index),
            ) else {
                continue;
            };
            if producer.is_empty() || consumer == Some(view) {
                continue;
            }
            let producer_path = format!("{producer}/");
            let Some(capture_path) = path.strip_prefix(&producer_path) else {
                if producer_path.starts_with(path) {
                    choices.insert(
                        format!("{capture_prefix}{producer_path}"),
                        "Capture producer viewport",
                    );
                }
                continue;
            };
            for row in scene_view_rows(tokens, view, "scene-captures").unwrap_or_default() {
                if scene_row_field(tokens, row, "enabled")
                    .is_some_and(|value| value.text == "false")
                {
                    continue;
                }
                let Some(capture) = scene_row_string(tokens, row, "name")
                    .filter(|name| !name.is_empty() && !name.contains('/'))
                else {
                    continue;
                };
                let pass_path = format!("{capture}/");
                if let Some(partial) = capture_path.strip_prefix(&pass_path) {
                    let stencil = (attachment == Some("stencil"))
                        .then_some(("stencil", "Hardware stencil mask"));
                    for (candidate, detail) in xrack_parser::builtins::SCENE_CAPTURE_ATTACHMENTS
                        .iter()
                        .copied()
                        .chain(stencil)
                    {
                        if candidate.starts_with(partial)
                            && attachment.is_none_or(|kind| kind == candidate)
                        {
                            choices.insert(
                                format!("{capture_prefix}{producer_path}{pass_path}{candidate}"),
                                detail,
                            );
                        }
                    }
                    for output in named_attachment_tokens(tokens, row, attachment)
                        .filter_map(|output| serde_json::from_str::<String>(output.text).ok())
                        .filter(|output| output.starts_with(partial))
                    {
                        choices.insert(
                            format!("{capture_prefix}{producer_path}{pass_path}{output}"),
                            "Published named attachment",
                        );
                    }
                } else if pass_path.starts_with(capture_path) {
                    choices.insert(
                        format!("{capture_prefix}{producer_path}{pass_path}"),
                        "Named scene capture",
                    );
                }
            }
        }
        return Some(
            choices
                .into_iter()
                .map(|(name, detail)| {
                    let escaped = json!(name).to_string();
                    json!({"label": name, "kind": 12, "detail": detail,
                "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
                })
                .collect(),
        );
    }
    if let Some(kind) = attachment {
        if let Some((capture, partial)) = prefix.rsplit_once('/') {
            let row = named_capture_row(tokens, consumer?, capture)?;
            return Some(
                named_attachment_tokens(tokens, row, Some(kind))
                    .filter_map(|output| serde_json::from_str::<String>(output.text).ok())
                    .filter(|output| output.starts_with(partial))
                    .map(|output| {
                        let name = format!("{capture}/{output}");
                        let escaped = json!(name).to_string();
                        json!({"label": name, "kind": 12, "detail": "Named attachment",
                        "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
                    })
                    .collect(),
            );
        }
        let mut items = scene_effect_buffer_values(source, tokens, cursor).unwrap_or_default();
        if !prefix.is_empty() && capture_prefix.starts_with(prefix) {
            items.push(json!({"label": capture_prefix, "kind": 12, "detail": format!("Published capture {kind}"),
                "documentation": format!("Use capture:<viewport texture-source>/<capture name>/{kind}."),
                "textEdit": {"range": range, "newText": capture_prefix}}));
        }
        return Some(items);
    }
    let names: BTreeSet<_> = tokens
        .windows(3)
        .filter_map(|window| {
            let [field, colon, value] = window else {
                return None;
            };
            if !matches!(colon.text, ":" | "<-") || !value.quoted() {
                return None;
            }
            let scope = index.scope_at(field.range.start);
            if index.component(scope) != Some(component)
                || !matches!(
                    (field.text, &index.scopes[scope].role),
                    (
                        "texture-source",
                        Role::Element {
                            kind: "Rectangle" | "SceneView3D",
                            ..
                        }
                    ) | ("output-texture", Role::Element { kind: "Canvas", .. })
                )
            {
                return None;
            }
            serde_json::from_str::<String>(value.text)
                .ok()
                .filter(|name| !name.is_empty() && name.starts_with(prefix))
        })
        .collect();
    let mut items: Vec<_> = names
        .into_iter()
        .map(|name| {
            let escaped = json!(name).to_string();
            json!({"label": name, "kind": 12, "detail": "Live item texture source",
            "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
        })
        .collect();
    let native = xrack_parser::builtins::NATIVE_TEXTURE_PREFIX;
    if !prefix.is_empty() && prefix != native && native.starts_with(prefix) {
        items.push(json!({
            "label": native,
            "kind": 12,
            "detail": "Host GPU texture source",
            "documentation": "Append the name passed to Rust register_scene_texture. The current host supplies the texture when it is used.",
            "textEdit": {"range": range, "newText": native},
        }));
    }
    if !prefix.is_empty() && capture_prefix.starts_with(prefix) {
        items.push(
            json!({"label": capture_prefix, "kind": 12, "detail": "Scene capture output",
            "documentation": "Use capture:<viewport texture-source>/<capture name>/<attachment>.",
            "textEdit": {"range": range, "newText": capture_prefix}}),
        );
    }
    Some(items)
}

fn in_shader_texture_inputs(tokens: &[Token<'_>], field: usize) -> bool {
    enclosing_block(tokens, field)
        .and_then(|row| enclosing_array(tokens, row))
        .and_then(|array| tokens.get(array.checked_sub(2)?..array))
        .is_some_and(|prefix| {
            matches!(
                prefix[0].text,
                "buffers" | "shader-textures" | "augment-textures"
            ) && matches!(prefix[1].text, ":" | "<-")
        })
}

fn spatial_declaration<'a>(tokens: &[Token<'a>], id: &Token<'_>) -> Option<(usize, &'a str)> {
    let start = tokens.partition_point(|token| token.range.start < id.range.start);
    Some((start + 3, tokens.get(start + 2)?.text))
}

fn spatial_lod_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
    property: &str,
) -> Option<SceneRowReference<'a>> {
    let (field, literal) = spatial_reference_literal(tokens, cursor, property)?;
    let origin = enclosing_block(tokens, field)?;
    let kind = tokens.get(origin.checked_sub(1)?)?.text;
    if !(kind == "Model3D" || kind == "Node3D" && property == "lod-camera") {
        return None;
    }
    let view = enclosing_spatial_view(tokens, origin)?;
    let mut targets = spatial_node_targets(tokens, view, origin, false);
    targets.retain(|_, target| {
        let Some(target) = target else { return false };
        let Some((row, kind)) = spatial_declaration(tokens, target) else {
            return false;
        };
        match (property, kind) {
            ("lod-camera", "Camera3D") => true,
            ("lod-camera", "Model3D") => scene_row_asset_with_bindings(tokens, row).is_some(),
            ("lod-of", "Model3D") => literal_field_value(tokens, row, "lod-of").is_none(),
            _ => false,
        }
    });
    Some(SceneRowReference { literal, targets })
}

pub(super) fn lod_model_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(spatial_lod_reference(tokens, cursor, "lod-of")?.values(source, cursor, "Primary Model3D"))
}

pub(super) fn lod_model_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    spatial_lod_reference(tokens, cursor, "lod-of")?.definition(source, uri)
}

fn lod_camera_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(&'a Token<'a>, Vec<usize>)> {
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (field.text == "lod-camera"
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let row = enclosing_block(tokens, field)?;
    let list = enclosing_array(tokens, row)?;
    let mut rows: BTreeSet<_> = scene_array_rows(tokens, list).into_iter().collect();
    for (index, window) in tokens.windows(2).enumerate() {
        if window[0].text == "SceneView3D"
            && window[1].text == "{"
            && let Some(model) = scene_view_rows(tokens, index + 1, "model")
            && model.contains(&row)
        {
            rows.extend(model);
        }
    }
    Some((literal, rows.into_iter().collect()))
}

fn authored_camera(tokens: &[Token<'_>], row: usize) -> bool {
    scene_row_string(tokens, row, "camera-kind").is_some_and(|kind| {
        xrack_parser::builtins::SCENE_CAMERA_KINDS
            .iter()
            .any(|(name, _)| *name == kind)
    })
}

pub(super) fn lod_camera_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    if let Some(reference) = spatial_lod_reference(tokens, cursor, "lod-camera") {
        let target: String = serde_json::from_str(reference.literal.text).ok()?;
        let resolve = |path: &str| reference.targets.get(path).copied().flatten();
        let kind = |token: &Token<'_>| spatial_declaration(tokens, token).map(|(_, kind)| kind);
        let local = resolve(&target).filter(|token| kind(token) == Some("Camera3D"));
        let imported = target
            .rsplit_once('/')
            .and_then(|(owner, _)| resolve(owner).filter(|token| kind(token) == Some("Model3D")));
        let token = local.or(imported)?;
        return Some(
            json!({"uri": uri, "range": source.range(token.range.start, token.range.end)}),
        );
    }
    let (literal, rows) = lod_camera_reference(tokens, cursor)?;
    let target: String = serde_json::from_str(literal.text).ok()?;
    let (name, imported) = target
        .rsplit_once('/')
        .map_or((target.as_str(), false), |(owner, _)| (owner, true));
    let mut targets = rows.into_iter().filter(|&row| {
        scene_row_string(tokens, row, "id").as_deref() == Some(name)
            && if imported {
                scene_row_asset_with_bindings(tokens, row).is_some()
            } else {
                authored_camera(tokens, row)
            }
    });
    let row = targets.next()?;
    if targets.next().is_some() {
        return None;
    }
    let id = scene_row_field(tokens, row, "id")?;
    Some(json!({"uri": uri, "range": source.range(id.range.start + 1, id.range.end - 1)}))
}

fn authored_camera_items(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    literal: &Token<'_>,
    cursor: usize,
    rows: Vec<usize>,
) -> Vec<Value> {
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let names: BTreeSet<_> = rows
        .into_iter()
        .filter(|&row| authored_camera(tokens, row))
        .filter_map(|row| scene_row_string(tokens, row, "id"))
        .filter(|name| !name.is_empty() && name.starts_with(prefix))
        .collect();
    names
        .into_iter()
        .map(|name| {
            let escaped = json!(name).to_string();
            json!({"label": name, "kind": 12, "detail": "Scene camera",
            "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
        })
        .collect()
}

pub(super) fn scene_camera_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: Option<&Workspace<'_>>,
) -> Option<Vec<Value>> {
    if let Some(mut reference) = spatial_lod_reference(tokens, cursor, "lod-camera") {
        let prefix = &reference.literal.text[1..cursor - reference.literal.range.start];
        let asset = prefix.rsplit_once('/').and_then(|(owner, _)| {
            let target = reference.targets.get(owner).copied().flatten()?;
            let (row, kind) = spatial_declaration(tokens, target)?;
            (kind == "Model3D")
                .then(|| scene_row_asset_with_bindings(tokens, row))
                .flatten()
        });
        reference.targets.retain(|_, target| {
            target
                .and_then(|token| spatial_declaration(tokens, token))
                .is_some_and(|(_, kind)| kind == "Camera3D")
        });
        let literal = reference.literal;
        let mut items = reference.values(source, cursor, "Scene camera");
        if let (Some(asset), Some(workspace)) = (asset, workspace)
            && let Some(imported) =
                imported_camera_items(source, literal, cursor, &asset, workspace)
        {
            items.extend(imported);
        }
        return Some(items);
    }
    if let Some((literal, rows)) = lod_camera_reference(tokens, cursor) {
        let prefix = &literal.text[1..cursor - literal.range.start];
        if let Some((owner, _)) = prefix.rsplit_once('/') {
            let assets: BTreeSet<_> = rows
                .into_iter()
                .filter(|&row| scene_row_string(tokens, row, "id").as_deref() == Some(owner))
                .filter_map(|row| scene_row_asset_with_bindings(tokens, row))
                .collect();
            if assets.len() != 1 {
                return None;
            }
            return imported_camera_items(source, literal, cursor, assets.first()?, workspace?);
        }
        return Some(authored_camera_items(source, tokens, literal, cursor, rows));
    }
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (field.text == "camera"
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let container = enclosing_block(tokens, field)?;
    let view = if tokens.get(container.checked_sub(1)?)?.text == "SceneView3D" {
        container
    } else {
        let captures = enclosing_array(tokens, container)?;
        let [property, colon] = tokens.get(captures.checked_sub(2)?..captures)? else {
            return None;
        };
        if property.text != "scene-captures" || !matches!(colon.text, ":" | "<-") {
            return None;
        }
        let view = enclosing_block(tokens, captures)?;
        if tokens.get(view.checked_sub(1)?)?.text != "SceneView3D" {
            return None;
        }
        view
    };
    let prefix = &literal.text[1..cursor - literal.range.start];
    if !prefix.contains('/') {
        let rows = scene_view_rows(tokens, view, "model").unwrap_or_default();
        return Some(authored_camera_items(source, tokens, literal, cursor, rows));
    }
    let workspace = workspace?;
    let (owner, _) = prefix.rsplit_once('/')?;
    let mut open = view;
    let component = loop {
        open = enclosing_block(tokens, open)?;
        let mut header = tokens[..open]
            .iter()
            .rev()
            .filter(|token| token.code())
            .take_while(|token| !matches!(token.text, "{" | "}" | ";"));
        if header.any(|token| token.text == "component") {
            break open;
        }
    };
    let mut depth = 1usize;
    let tail = &tokens[component + 1..];
    let end = tail
        .iter()
        .position(|token| {
            if token.code() {
                match token.text {
                    "{" => depth += 1,
                    "}" => depth -= 1,
                    _ => {}
                }
            }
            depth == 0
        })
        .unwrap_or(tail.len());
    let assets: BTreeSet<_> = tail[..end]
        .windows(3)
        .enumerate()
        .filter_map(|(offset, window)| {
            let [id, colon, name] = window else {
                return None;
            };
            if id.text != "id"
                || !matches!(colon.text, ":" | "<-")
                || !name.quoted()
                || serde_json::from_str::<String>(name.text).ok().as_deref() != Some(owner)
            {
                return None;
            }
            scene_row_asset(tokens, enclosing_block(tokens, component + 1 + offset)?)
        })
        .collect();
    if assets.len() != 1 {
        return None;
    }
    imported_camera_items(source, literal, cursor, assets.first()?, workspace)
}

fn imported_camera_items(
    source: &Source<'_>,
    literal: &Token<'_>,
    cursor: usize,
    asset: &str,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let prefix = &literal.text[1..cursor - literal.range.start];
    let (owner, _) = prefix.rsplit_once('/')?;
    let metadata = scene_metadata(asset, workspace)?;
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let range = &range;
    Some(metadata.camera_nodes().into_iter().flat_map(|(index, kind, alias)| {
        [Some(format!("{owner}/#{index}")), alias.map(|alias| format!("{owner}/{alias}"))]
            .into_iter().flatten().filter(|label| label.starts_with(prefix)).map(move |label| {
                let replacement = json!(label).to_string();
                json!({"label": label, "kind": 12, "detail": format!("glTF {kind} camera"),
                    "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]}})
            })
    }).collect())
}

fn in_named_record_list(tokens: &[Token<'_>], position: usize, name: &str) -> bool {
    enclosing_block(tokens, position)
        .and_then(|row| enclosing_array(tokens, row))
        .and_then(|list| tokens.get(list.checked_sub(2)?..list))
        .is_some_and(|prefix| prefix[0].text == name && matches!(prefix[1].text, ":" | "<-"))
}

fn in_named_record(tokens: &[Token<'_>], position: usize, name: &str) -> bool {
    let Some(record) =
        enclosing_block(tokens, position).and_then(|open| tokens.get(open.checked_sub(1)?))
    else {
        return false;
    };
    tokens.windows(3).any(|field| {
        field[0].text == name && matches!(field[1].text, ":" | "<-") && field[2].text == record.text
    })
}

fn in_authored_geometry(tokens: &[Token<'_>], position: usize) -> bool {
    if in_named_record(tokens, position, "geometry") {
        return true;
    }
    let Some(record) =
        enclosing_block(tokens, position).and_then(|open| tokens.get(open.checked_sub(1)?))
    else {
        return false;
    };
    tokens.windows(3).enumerate().any(|(index, field)| {
        field[0].text == "struct"
            && field[1].text == record.text
            && field[2].text == "{"
            && literal_field_value(tokens, index + 2, "vertices").is_some()
    })
}

fn in_collision_shapes(tokens: &[Token<'_>], position: usize) -> bool {
    let Some(record) =
        enclosing_block(tokens, position).and_then(|open| tokens.get(open.checked_sub(1)?))
    else {
        return false;
    };
    record.text == "CollisionShape3D"
        || tokens.windows(4).any(|field| {
            field[0].text == "collision-shapes"
                && matches!(field[1].text, ":" | "<-")
                && field[2].text == "["
                && field[3].text == record.text
        })
}

fn physics_shape_argument(tokens: &[Token<'_>], position: usize) -> Option<PhysicsFunction> {
    use xrack_parser::builtins::{self, FunctionKind};
    let list = enclosing_array(tokens, enclosing_block(tokens, position)?)?;
    super::symbols::active_calls(tokens[..list].iter()).find_map(|(callee, argument)| {
        let [receiver, dot, name] = tokens.get(callee.checked_sub(2)?..=callee)? else {
            return None;
        };
        if argument != 3 || receiver.text != "Physics3D" || dot.text != "." {
            return None;
        }
        let FunctionKind::Physics(kind) = builtins::function(receiver.text, name.text)?.kind else {
            return None;
        };
        kind.uses_shape_list().then_some(kind)
    })
}

fn joint_endpoint_options(
    tokens: &[Token<'_>],
    text_len: usize,
    cursor: usize,
    prefix: &str,
    range: &Value,
) -> Option<Vec<Value>> {
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, text_len);
    let joint = &index.scopes[index.scope_at(cursor)];
    if !matches!(
        joint.role,
        Role::Element {
            kind: "PhysicsJoint3D",
            ..
        }
    ) {
        return None;
    }
    Some(
        index
            .scopes
            .iter()
            .filter_map(|scope| {
                let Role::Element {
                    kind: "RigidBody3D",
                    id: Some(id),
                } = scope.role
                else {
                    return None;
                };
                (scope.parent == joint.parent && id.starts_with(prefix)).then(|| {
                    json!({
                        "label": id,
                        "kind": 12,
                        "detail": "rigid body in this viewport",
                        "textEdit": {"range": range, "newText": id},
                    })
                })
            })
            .collect(),
    )
}

pub(super) fn scene_uv_slots(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let number = |token: &&Token<'_>| {
        token.range.start <= cursor
            && cursor <= token.range.end
            && !token.text.is_empty()
            && token.text.bytes().all(|byte| byte.is_ascii_digit())
    };
    let typed = end
        .checked_sub(1)
        .and_then(|index| tokens.get(index))
        .filter(number);
    let field_end = end - usize::from(typed.is_some());
    let field_index = field_end.checked_sub(2)?;
    let [field, colon] = tokens.get(field_index..field_end)? else {
        return None;
    };
    if field.text != "uv-set" || !matches!(colon.text, ":" | "<-") {
        return None;
    }
    let material_fields = xrack_parser::builtins::SCENE_MATERIAL_MAP_FIELDS
        .iter()
        .copied();
    if !material_fields
        .chain(["base-item"])
        .any(|name| in_named_record(tokens, field_index, name))
    {
        return None;
    }
    let prefix = typed.map_or("", |token| &token.text[..cursor - token.range.start]);
    let range = typed
        .or_else(|| tokens.get(end).filter(number))
        .map_or_else(
            || source.range(cursor, cursor),
            |token| source.range(token.range.start, token.range.end),
        );
    Some(
        ["0", "1"]
            .into_iter()
            .filter(|slot| slot.starts_with(prefix))
            .map(|slot| {
                json!({
                    "label": slot, "kind": 12, "detail": format!("Texture coordinate set {slot}"),
                    "textEdit": { "range": range, "newText": slot },
                })
            })
            .collect(),
    )
}

pub(super) fn scene_string_options(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    text_len: usize,
) -> Option<Vec<Value>> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let [field, colon, literal] = tokens.get(end.checked_sub(3)?..end)? else {
        return None;
    };
    if matches!(field.text, "first" | "second")
        && matches!(colon.text, ":" | "<-")
        && literal.text.starts_with('"')
        && literal.blocks_completion(cursor)
    {
        let prefix = &literal.text[1..cursor - literal.range.start];
        let range = source.range(
            literal.range.start + 1,
            literal.range.end - usize::from(literal.quoted()),
        );
        return joint_endpoint_options(tokens, text_len, cursor, prefix, &range);
    }
    let physics = if field.text == "shape" {
        physics_shape_argument(tokens, end - 3)
    } else {
        None
    };
    let options = match field.text {
        "mesh" | "emitter-mesh" | "particle-model" | "attractor-mesh" => {
            xrack_parser::builtins::SCENE_PRIMITIVE_MESHES
        }
        "shape" if physics.is_some() || in_collision_shapes(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_COLLISION_SHAPES
        }
        "shape" => xrack_parser::builtins::SCENE_PARAMETRIC_SHAPES,
        "area-shape" => xrack_parser::builtins::AREA_2D_SHAPES,
        "topology" if in_authored_geometry(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_MESH_TOPOLOGIES
        }
        "body-kind" => xrack_parser::builtins::SCENE_PHYSICS_BODY_KINDS,
        "mass-mode" => xrack_parser::builtins::SCENE_PHYSICS_MASS_MODES,
        "joint-kind" => xrack_parser::builtins::SCENE_PHYSICS_JOINT_KINDS,
        "camera-kind" => xrack_parser::builtins::SCENE_CAMERA_KINDS,
        "camera-fov-axis" => xrack_parser::builtins::SCENE_CAMERA_FOV_AXES,
        "billboard-mode" => xrack_parser::builtins::ITEM_2D_BILLBOARD_MODES,
        "distance-model" => xrack_parser::builtins::SOUND_DISTANCE_MODELS,
        "spatial-mode" => xrack_parser::builtins::SOUND_SPATIAL_MODES,
        "camera-clip-space" => xrack_parser::builtins::SCENE_CAMERA_CLIP_SPACES,
        "skybox-mode" => xrack_parser::builtins::SCENE_SKYBOX_MODES,
        "material-workflow" => xrack_parser::builtins::SCENE_MATERIAL_WORKFLOWS,
        "alpha-mode" => xrack_parser::builtins::SCENE_ALPHA_MODES,
        "color-model" => xrack_parser::builtins::SCENE_RANDOM_COLOR_MODELS,
        "blend-mode" if in_named_record(tokens, end - 3, "pipeline-state") => {
            xrack_parser::builtins::SCENE_CAPTURE_BLENDS
        }
        "blend-mode" => xrack_parser::builtins::SCENE_MATERIAL_BLEND_MODES,
        "compare" if in_named_record(tokens, end - 3, "stencil") => {
            xrack_parser::builtins::SCENE_CAPTURE_DEPTH_COMPARES
        }
        "fail" | "depth-fail" | "pass" if in_named_record(tokens, end - 3, "stencil") => {
            xrack_parser::builtins::SCENE_CAPTURE_STENCIL_OPS
        }
        "color-operation" | "alpha-operation"
            if in_named_record(tokens, end - 3, "target-blend")
                || in_named_record_list(tokens, end - 3, "target-blends") =>
        {
            xrack_parser::builtins::SCENE_CAPTURE_BLEND_OPERATIONS
        }
        "source-color" | "destination-color" | "source-alpha" | "destination-alpha"
            if in_named_record(tokens, end - 3, "target-blend")
                || in_named_record_list(tokens, end - 3, "target-blends") =>
        {
            xrack_parser::builtins::SCENE_CAPTURE_BLEND_FACTORS
        }
        "depth-compare" => xrack_parser::builtins::SCENE_CAPTURE_DEPTH_COMPARES,
        "polygon-mode" => xrack_parser::builtins::SCENE_CAPTURE_POLYGON_MODES,
        "material-mode" if in_named_record_list(tokens, end - 3, "subpasses") => {
            xrack_parser::builtins::SCENE_CAPTURE_MATERIAL_MODES
        }
        "depth-draw-mode" => xrack_parser::builtins::SCENE_DEPTH_DRAW_MODES,
        "cull-mode" => xrack_parser::builtins::SCENE_CULL_MODES,
        "wrap-u" | "wrap-v" | "wrap-w" => xrack_parser::builtins::SCENE_TEXTURE_WRAP,
        "min-filter" | "mag-filter" => xrack_parser::builtins::SCENE_TEXTURE_FILTER,
        "filter" if in_shader_texture_inputs(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_TEXTURE_FILTER
        }
        "attachment" if in_named_record_list(tokens, end - 3, "target-blends") => {
            xrack_parser::builtins::SCENE_CAPTURE_TARGET_BLEND_ATTACHMENTS
        }
        "attachment" if in_shader_texture_inputs(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_CAPTURE_ATTACHMENTS
        }
        "color-space" if in_shader_texture_inputs(tokens, end - 3) => {
            xrack_parser::builtins::SCENE_EFFECT_COLOR_SPACES
        }
        "renderables"
            if enclosing_block(tokens, end - 3)
                .and_then(|row| enclosing_array(tokens, row))
                .and_then(|list| tokens.get(list.checked_sub(2)?..list))
                .is_some_and(|prefix| {
                    matches!(prefix[0].text, "scene-captures" | "subpasses")
                        && matches!(prefix[1].text, ":" | "<-")
                }) =>
        {
            xrack_parser::builtins::SCENE_CAPTURE_RENDERABLES
        }
        "output-format"
        | "color-format"
        | "material-data-format"
        | "material-data-1-format"
        | "material-data-2-format" => xrack_parser::builtins::SCENE_EFFECT_FORMATS,
        "format" if in_named_record_list(tokens, end - 3, "color-attachments") => {
            xrack_parser::builtins::SCENE_EFFECT_FORMATS
        }
        "format" if in_named_record(tokens, end - 3, "depth-stencil-attachment") => {
            xrack_parser::builtins::SCENE_CAPTURE_DEPTH_FORMATS
        }
        "mip-filter" => xrack_parser::builtins::SCENE_TEXTURE_MIPS,
        "refresh-mode" => xrack_parser::builtins::REFLECTION_REFRESH_MODES,
        "time-slicing" => xrack_parser::builtins::REFLECTION_TIME_SLICING,
        "kind"
            if enclosing_block(tokens, end - 3)
                .and_then(|open| tokens.get(open.checked_sub(1)?))
                .is_some_and(|kind| kind.text == "Light3D") =>
        {
            xrack_parser::builtins::SCENE_LIGHT_KINDS
        }
        "kind"
            if enclosing_block(tokens, end - 3)
                .and_then(|row| enclosing_array(tokens, row))
                .and_then(|list| tokens.get(list.checked_sub(2)?..list))
                .is_some_and(|prefix| {
                    matches!(prefix[0].text, "lights" | "particle-lights") && prefix[1].text == ":"
                }) =>
        {
            xrack_parser::builtins::SCENE_LIGHT_KINDS
        }
        "shadow-filter" => xrack_parser::builtins::SCENE_SHADOW_FILTERS,
        "shadow-sampling" => xrack_parser::builtins::SCENE_SHADOW_SAMPLING,
        "bake-mode" => xrack_parser::builtins::SCENE_LIGHT_BAKE_MODES,
        "lightmap-mode" => xrack_parser::builtins::LIGHTMAP_MODES,
        "bake-role" => xrack_parser::builtins::SCENE_BAKE_ROLES,
        "scope" => xrack_parser::builtins::SECTION_PLANE_SCOPES,
        "interpolation" => xrack_parser::builtins::PATH3D_INTERPOLATION,
        "sweep-profile" => xrack_parser::builtins::PATH3D_SWEEP_PROFILES,
        "fog-shape" => xrack_parser::builtins::FOG_VOLUME_SHAPES,
        "sprite-playback" => xrack_parser::builtins::PARTICLE_SPRITE_PLAYBACK,
        "particle-blend-mode" => xrack_parser::builtins::PARTICLE_BLEND_MODES,
        "model-blend-mode" => xrack_parser::builtins::MODEL_BLEND_MODES,
        "model-blend-order" => xrack_parser::builtins::MODEL_BLEND_ORDERS,
        "particle-sort-mode" => xrack_parser::builtins::PARTICLE_SORT_MODES,
        "follow-burst-at" => xrack_parser::builtins::FOLLOW_BURST_EVENTS,
        "trail-texcoord-mode" => xrack_parser::builtins::TRAIL_TEXCOORD_MODES,
        "emitter-shape" => xrack_parser::builtins::PARTICLE_EMITTER_SHAPES,
        "attractor-shape" => xrack_parser::builtins::PARTICLE_ATTRACTOR_SHAPES,
        "affector-kind" => xrack_parser::builtins::PARTICLE_AFFECTOR_KINDS,
        "scale-mode" => xrack_parser::builtins::PARTICLE_SCALE_MODES,
        "scale-easing" => xrack_parser::builtins::PARTICLE_SCALE_EASINGS,
        "velocity-mode" => xrack_parser::builtins::PARTICLE_VELOCITY_MODES,
        "particle-align-mode" => xrack_parser::builtins::PARTICLE_ALIGNMENT_MODES,
        "fade-in-effect" | "fade-out-effect" => xrack_parser::builtins::PARTICLE_FADE_EFFECTS,
        xrack_parser::builtins::SCENE_REPEATER_MODEL_ACCESS => {
            xrack_parser::builtins::SCENE_REPEATER_ACCESS_MODES
        }
        "temporal-aa-mode" => xrack_parser::builtins::TEMPORAL_AA_MODES,
        "render-mode" => xrack_parser::builtins::SCENE_RENDER_MODES,
        "render-format" => xrack_parser::builtins::SCENE_RENDER_FORMATS,
        "oit-method" => xrack_parser::builtins::SCENE_OIT_METHODS,
        "bloom-blend-mode" => xrack_parser::builtins::SCENE_BLOOM_BLEND_MODES,
        "material-debug" => xrack_parser::builtins::SCENE_MATERIAL_DEBUG_MODES,
        "shadow-map-precision" => xrack_parser::builtins::SCENE_SHADOW_PRECISIONS,
        "render-overrides" => xrack_parser::builtins::SCENE_RENDER_OVERRIDES,
        property if xrack_parser::builtins::SCENE_VERTEX_MASK_FIELDS.contains(&property) => {
            xrack_parser::builtins::SCENE_VERTEX_MASK_CHANNELS
        }
        property => {
            let (_, rgb) = xrack_parser::builtins::SCENE_MATERIAL_CHANNEL_FIELDS
                .iter()
                .find(|(name, _)| *name == property)?;
            if *rgb {
                xrack_parser::builtins::COLOR_TEXTURE_CHANNELS
            } else {
                xrack_parser::builtins::SCALAR_TEXTURE_CHANNELS
            }
        }
    };
    if !matches!(colon.text, ":" | "<-")
        || !literal.text.starts_with('"')
        || !literal.blocks_completion(cursor)
    {
        return None;
    }
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, text_len);
    let role = index.scopes[index.scope_at(cursor)].role;
    let direct_light = matches!(
        role,
        Role::Element {
            kind: "Light3D",
            ..
        } | Role::Component {
            base: "Light3D",
            ..
        }
    );
    if !(if field.text == xrack_parser::builtins::SCENE_REPEATER_MODEL_ACCESS {
        matches!(
            role,
            Role::Element {
                kind: "Repeater3D",
                ..
            }
        )
    } else if matches!(field.text, "shape" | "body-kind" | "joint-kind")
        && matches!(
            role,
            Role::Element {
                kind: "CollisionShape3D" | "RigidBody3D" | "PhysicsJoint3D",
                ..
            }
        )
    {
        true
    } else if field.text == "area-shape" {
        matches!(
            role,
            Role::Element { kind: "Area2D", .. } | Role::Component { base: "Area2D", .. }
        )
    } else if field.text == "mass-mode" {
        matches!(
            role,
            Role::Element {
                kind: "RigidBody3D",
                ..
            } | Role::Component {
                base: "RigidBody3D",
                ..
            }
        )
    } else if matches!(
        field.text,
        "camera-kind" | "camera-fov-axis" | "camera-clip-space"
    ) {
        matches!(
            role,
            Role::RecordValue(_)
                | Role::Element {
                    kind: "Camera3D",
                    ..
                }
                | Role::Component {
                    base: "Camera3D",
                    ..
                }
        )
    } else if field.text == "billboard-mode" {
        matches!(
            role,
            Role::Element { kind: "Item2D", .. } | Role::Component { base: "Item2D", .. }
        )
    } else if matches!(
        field.text,
        "lightmap-mode" | "bake-role" | "model-blend-mode" | "model-blend-order"
    ) {
        matches!(
            role,
            Role::RecordValue(_)
                | Role::Element {
                    kind: "Model3D",
                    ..
                }
                | Role::Component {
                    base: "Model3D",
                    ..
                }
        )
    } else if direct_light
        && matches!(
            field.text,
            "kind" | "shadow-filter" | "shadow-sampling" | "shadow-map-precision" | "bake-mode"
        )
    {
        true
    } else if matches!(field.text, "refresh-mode" | "time-slicing")
        && matches!(
            role,
            Role::Element {
                kind: "ReflectionProbe3D",
                ..
            } | Role::Component {
                base: "ReflectionProbe3D",
                ..
            }
        )
    {
        true
    } else if matches!(field.text, "interpolation" | "sweep-profile") {
        matches!(
            role,
            Role::Element { kind: "Path3D", .. } | Role::Component { base: "Path3D", .. }
        )
    } else if field.text == "scope" {
        matches!(
            role,
            Role::Element {
                kind: "SectionPlane3D",
                ..
            } | Role::Component {
                base: "SectionPlane3D",
                ..
            }
        )
    } else if field.text == "fog-shape"
        && matches!(
            role,
            Role::Element {
                kind: "FogVolume3D",
                ..
            } | Role::Component {
                base: "FogVolume3D",
                ..
            }
        )
    {
        true
    } else if matches!(field.text, "distance-model" | "spatial-mode") {
        matches!(
            role,
            Role::Element {
                kind: "SoundEffect",
                ..
            }
        )
    } else if matches!(
        field.text,
        "temporal-aa-mode"
            | "render-mode"
            | "render-format"
            | "render-overrides"
            | "material-debug"
            | "oit-method"
            | "bloom-blend-mode"
    ) {
        matches!(
            role,
            Role::Element {
                kind: "SceneView3D",
                ..
            }
        )
    } else {
        matches!(
            role,
            Role::RecordValue(_)
                | Role::Element {
                    kind: "ParticleEmitter3D" | "ParticleAffector3D",
                    ..
                }
        ) || field.text == "shadow-map-precision"
            && matches!(
                role,
                Role::Element {
                    kind: "SceneView3D",
                    ..
                }
            )
    }) {
        return None;
    }
    let inherit_precision = field.text == "shadow-map-precision"
        && (direct_light || matches!(role, Role::RecordValue(_)));
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let named_outputs: BTreeSet<_> = (field.text == "attachment")
        .then(|| capture_output_declarations(tokens, end - 3))
        .flatten()
        .into_iter()
        .flatten()
        .filter_map(|name| serde_json::from_str::<String>(name.text).ok())
        .collect();
    Some(
        options
            .iter()
            .copied()
            .chain(
                named_outputs
                    .iter()
                    .map(|name| (name.as_str(), "Named capture color attachment")),
            )
            .filter(|(kind, _)| physics != Some(PhysicsFunction::AddTrigger) || *kind != "mesh")
            .chain(
                physics
                    .is_some()
                    .then_some(("convex-mesh", "Convex hull of the mesh resource")),
            )
            .chain(
                physics
                    .is_some_and(|kind| kind != PhysicsFunction::AddTrigger)
                    .then_some((
                        "heightfield",
                        "Grid of heights from a heightfield PNG for a fixed or kinematic body",
                    )),
            )
            .chain(
                (physics == Some(PhysicsFunction::AddBody))
                    .then_some(("plane", "Fixed plane, the only shape of a zero-mass body")),
            )
            .chain(inherit_precision.then_some(("inherit", "Use the viewport's shadow precision")))
            .filter(|(kind, _)| kind.starts_with(prefix))
            .map(|(kind, detail)| {
                json!({
                    "label": kind,
                    "kind": 12,
                    "detail": detail,
                    "textEdit": {"range": range, "newText": kind},
                })
            })
            .collect(),
    )
}

fn scene_metadata(
    asset: &str,
    workspace: &Workspace<'_>,
) -> Option<xrack_parser::gltf_metadata::GltfMetadata> {
    let relative = Path::new(asset);
    if relative.is_absolute()
        || asset.contains(':')
        || !matches_asset_extension(relative, &["glb", "gltf"])
    {
        return None;
    }
    let path = workspace.entry.parent()?.join(relative);
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let size = usize::try_from(metadata.len()).ok()?;
    let mut file = fs::File::open(path).ok()?;
    let mut header = [0; 20];
    let header = &mut header[..size.min(20)];
    file.read_exact(header).ok()?;
    let json = xrack_parser::gltf_metadata::json_range(header, size)?;
    // Large GLBs can still have a small JSON chunk. The editor only reads that chunk.
    const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;
    if json.len() > MAX_JSON_BYTES {
        return None;
    }
    file.seek(SeekFrom::Start(json.start as u64)).ok()?;
    let mut bytes = vec![0; json.len()];
    file.read_exact(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

struct ObjMetadata {
    vertices: usize,
    faces: usize,
    default_slot: bool,
    names: Vec<String>,
}

impl ObjMetadata {
    fn slots(&self) -> impl Iterator<Item = (Cow<'_, str>, Option<&str>)> {
        self.default_slot
            .then_some((Cow::Borrowed("#default"), None))
            .into_iter()
            .chain(
                self.names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| (Cow::Owned(format!("#{index}")), Some(name.as_str()))),
            )
    }
}

fn obj_metadata(asset: &str, workspace: &Workspace<'_>) -> Option<ObjMetadata> {
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    let relative = Path::new(asset);
    if relative.is_absolute() || asset.contains(':') {
        return None;
    }
    let path = workspace.entry.parent()?.join(relative);
    let metadata = fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MAX_BYTES {
        return None;
    }
    let mut current = None;
    let mut seen = BTreeSet::new();
    let mut info = ObjMetadata {
        vertices: 0,
        faces: 0,
        default_slot: false,
        names: Vec::new(),
    };
    for (_, command, value) in xrack_parser::wavefront::directives(&text) {
        match command {
            "v" => info.vertices += 1,
            "usemtl" => current = Some(value).filter(|value| !value.is_empty()),
            "f" => {
                info.faces += 1;
                if let Some(name) = current {
                    if info.names.len() < 1024 && seen.insert(name) {
                        info.names.push(name.to_owned());
                    }
                } else {
                    info.default_slot = true;
                }
            }
            _ => {}
        }
    }
    Some(info)
}

fn heightfield_description(asset: &str, workspace: &Workspace<'_>) -> Option<String> {
    let relative = Path::new(asset);
    if relative.is_absolute() || asset.contains(':') {
        return None;
    }
    let path = workspace.entry.parent()?.join(relative);
    if !fs::metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut header = [0; 29];
    fs::File::open(path).ok()?.read_exact(&mut header).ok()?;
    if header[..16] != *b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"
        || header[25] != 0
        || !matches!(header[24], 8 | 16)
    {
        return None;
    }
    let width = u32::from_be_bytes(header[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(header[20..24].try_into().ok()?);
    let depth = header[24];
    Some(format!(
        "PNG heightfield · {width} × {height} samples · {depth}-bit grayscale\n\nImage columns map to +X and rows to +Z. Black is Y = 0 and white is Y = 1 before the model transform."
    ))
}

pub(super) fn ktx_texture_hover(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Value> {
    let (url, path) = tokens.windows(4).find_map(|tokens| {
        let [url, open, path, close] = tokens else {
            return None;
        };
        (matches!(url.text, "@texture-url" | "@environment-url")
            && open.text == "("
            && path.quoted()
            && matches!(close.text, ")" | ",")
            && (url.range.contains(&cursor) || path.range.contains(&cursor)))
        .then_some((url, path))
    })?;
    let asset: String = serde_json::from_str(path.text).ok()?;
    let relative = Path::new(&asset);
    if relative.is_absolute()
        || asset.contains(':')
        || !matches_asset_extension(relative, &["ktx", "ktx2"])
    {
        return None;
    }
    let file = workspace.entry.parent()?.join(relative);
    if !fs::metadata(&file).ok()?.is_file() {
        return None;
    }
    let mut header = [0; 64];
    fs::File::open(file).ok()?.read_exact(&mut header).ok()?;
    let (format, [width, height, faces, levels], big_endian) = match &header[..12] {
        b"\xABKTX 11\xBB\r\n\x1A\n" => {
            let big_endian = match &header[12..16] {
                [1, 2, 3, 4] => false,
                [4, 3, 2, 1] => true,
                _ => return None,
            };
            ("KTX", [36, 40, 52, 56], big_endian)
        }
        b"\xABKTX 20\xBB\r\n\x1A\n" => ("KTX2", [20, 24, 36, 40], false),
        _ => return None,
    };
    let field = |offset: usize| {
        let bytes = header.get(offset..offset + 4)?.try_into().ok()?;
        Some(if big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    };
    let (width, height, faces, levels) =
        (field(width)?, field(height)?, field(faces)?, field(levels)?);
    let kind = match faces {
        1 => "2D texture",
        6 => "cubemap",
        _ => return None,
    };
    if width == 0 || height == 0 {
        return None;
    }
    let mips = match levels {
        0 => "base level · mip generation requested".to_owned(),
        1 => "1 authored mip level".to_owned(),
        _ => format!("{levels} authored mip levels"),
    };
    let compression = match (format, field(12), field(44)) {
        ("KTX", _, _) if field(16) == Some(0) => " · GPU blocks",
        ("KTX2", Some(0), Some(2)) => " · Basis Universal + Zstandard",
        ("KTX2", Some(0), _) => " · Basis Universal",
        ("KTX2", _, Some(2)) => " · Zstandard",
        ("KTX2", _, Some(3)) => " · ZLIB",
        _ => "",
    };
    Some(json!({
        "contents": {"kind":"plaintext","value": format!("{format} {kind} · {width} × {height} · {mips}{compression}")},
        "range": source.range(url.range.start, path.range.end),
    }))
}

pub(super) fn mesh_asset_hover(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Value> {
    use std::fmt::Write;

    let (url, path) = tokens.windows(4).find_map(|tokens| {
        let [url, open, path, close] = tokens else {
            return None;
        };
        (url.text == "@mesh-url"
            && open.text == "("
            && path.quoted()
            && matches!(close.text, ")" | ",")
            && (url.range.contains(&cursor) || path.range.contains(&cursor)))
        .then_some((url, path))
    })?;
    let asset: String = serde_json::from_str(path.text).ok()?;
    if matches_asset_extension(Path::new(&asset), &[HEIGHTFIELD_EXTENSION]) {
        return Some(json!({
            "contents": {"kind": "plaintext", "value": heightfield_description(&asset, workspace)?},
            "range": source.range(url.range.start, path.range.end),
        }));
    }
    if matches_asset_extension(Path::new(&asset), &[OBJ_EXTENSION]) {
        let info = obj_metadata(&asset, workspace)?;
        let mut message = format!(
            "Wavefront OBJ · {} vertices · {} faces",
            info.vertices, info.faces
        );
        for (slot, name) in info.slots().take(16) {
            let _ = write!(message, "\n{slot}  {}", name.unwrap_or("implicit material"));
        }
        if info.names.len() + usize::from(info.default_slot) > 16 {
            message.push_str("\n…");
        }
        return Some(json!({
            "contents": {"kind": "plaintext", "value": message},
            "range": source.range(url.range.start, path.range.end),
        }));
    }
    let metadata = scene_metadata(&asset, workspace)?;
    let mut meshes = metadata.mesh_morph_counts().peekable();
    let mut message = String::new();
    if metadata.requires_mesh_quantization() {
        message.push_str("glTF quantized mesh attributes (KHR_mesh_quantization)");
    }
    for extension in metadata.meshopt_extensions() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        let _ = write!(
            message,
            "glTF meshopt-compressed buffer views ({extension})"
        );
    }
    if metadata.uses_draco_compression() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF Draco-compressed primitives (KHR_draco_mesh_compression)");
    }
    if metadata.uses_webp_textures() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF WebP material textures (EXT_texture_webp)");
    }
    if metadata.uses_basis_textures() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF Basis Universal material textures (KHR_texture_basisu)");
    }
    let primitives = metadata.primitive_summary();
    if primitives.modes[..4].iter().any(|count| *count != 0) {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF primitive topology");
        for (name, count) in [
            "POINTS",
            "LINES",
            "LINE_LOOP",
            "LINE_STRIP",
            "TRIANGLES",
            "TRIANGLE_STRIP",
            "TRIANGLE_FAN",
        ]
        .into_iter()
        .zip(primitives.modes)
        {
            if count != 0 {
                let _ = write!(message, "\n{name}  {count}");
            }
        }
        for (label, count) in [
            (
                "Base color + emission (no NORMAL)",
                primitives.point_line_unlit,
            ),
            (
                "Vertex lighting (NORMAL only)",
                primitives.point_line_normals,
            ),
            (
                "Authored tangent frame (NORMAL + TANGENT)",
                primitives.point_line_tangents,
            ),
        ] {
            if count != 0 {
                let _ = write!(message, "\n{label}  {count}");
            }
        }
        message.push_str("\nViewport picking uses point size and line width. World rays and mesh collision use triangle surfaces.");
    }
    let mut groups = metadata.gpu_instance_groups().peekable();
    if groups.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF GPU instancing (EXT_mesh_gpu_instancing)");
        for (index, name, count, attributes) in groups.by_ref().take(8) {
            let _ = write!(message, "\nNode #{index}");
            if let Some(name) =
                name.filter(|name| name.len() <= 80 && !name.chars().any(char::is_control))
            {
                let _ = write!(message, "  {name}");
            }
            if let Some(count) = count {
                let _ = write!(message, "  {count} instances");
            }
            let color = [INSTANCE_COLOR_ATTRIBUTE, INSTANCE_COLOR_ALIAS]
                .into_iter()
                .find(|name| attributes.contains_key(*name));
            if let Some(color) = color {
                let _ = write!(message, "\n  {color} → instance tint");
            }
            if attributes.contains_key(INSTANCE_DATA_ATTRIBUTE) {
                let _ = write!(
                    message,
                    "\n  {INSTANCE_DATA_ATTRIBUTE} → WGSL input.instance_data"
                );
            }
        }
        if groups.peek().is_some() {
            message.push_str("\n…");
        }
    }
    if meshes.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF morph targets for morph-weights");
        for (mesh, count) in meshes.by_ref().take(8) {
            let names = if count <= 32 {
                metadata.morph_target_names(mesh, count)
            } else {
                Vec::new()
            };
            let _ = write!(message, "\n\nMesh #{mesh}");
            for index in 0..count.min(32) {
                let _ = write!(message, "\ntarget-{index}");
                if let Some(alias) = names.get(index)
                    && name(alias)
                    && alias.len() <= 80
                    && alias
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                {
                    let _ = write!(message, "  {alias}");
                }
            }
            if count > 32 {
                message.push_str("\n…");
            }
        }
        if meshes.peek().is_some() {
            message.push_str("\n…");
        }
    }
    if (0..metadata.material_count()).any(|index| metadata.material_name(index).is_some()) {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF material slots");
        for index in 0..metadata.material_count().min(64) {
            let _ = write!(message, "\n#{index}");
            if let Some(name) = metadata.material_name(index) {
                let _ = write!(message, "  {name}");
            }
        }
        if metadata.uses_default_material() {
            message.push_str("\n#default  implicit material");
        }
    }
    let variants = metadata.material_variant_names();
    if variants.len() != 0 {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF material variants (material-variant)");
        for (index, name) in variants.take(64).enumerate() {
            let _ = write!(message, "\n#{index}");
            if name.len() <= 80 && !name.chars().any(char::is_control) {
                let _ = write!(message, "  {name}");
            }
        }
    }
    let mut extensions = metadata.material_extensions().peekable();
    if extensions.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF material extensions");
        for extension in extensions {
            let _ = write!(message, "\n{extension}");
        }
    }
    if metadata.uses_texture_transform() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str(
            "glTF texture coordinates\nKHR_texture_transform (offset, rotation, scale, UV set)",
        );
    }
    let cameras = metadata.camera_nodes();
    if !cameras.is_empty() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF camera nodes (use row-id/selector)");
        for &(index, kind, alias) in cameras.iter().take(8) {
            let _ = write!(message, "\n#{index}  {kind}");
            if let Some(alias) = alias.filter(|alias| alias.len() <= 80) {
                let _ = write!(message, "  {alias}");
            }
        }
        if cameras.len() > 8 {
            message.push_str("\n…");
        }
    }
    let mut lights = metadata.punctual_lights().peekable();
    if lights.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF punctual lights");
        for (index, kind, name) in lights.by_ref().take(8) {
            let _ = write!(message, "\nLight #{index}  {kind}");
            if let Some(name) = name.filter(|name| {
                !name.is_empty() && name.len() <= 80 && !name.chars().any(char::is_control)
            }) {
                let _ = write!(message, "  {name}");
            }
        }
        if lights.peek().is_some() {
            message.push_str("\n…");
        }
    }
    let mut filters = metadata.texture_min_filters().peekable();
    if filters.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF texture minification");
        for (index, filter) in filters.by_ref().take(8) {
            let _ = write!(message, "\nTexture #{index}  {filter}");
        }
        if filters.peek().is_some() {
            message.push_str("\n…");
        }
    }
    if message.is_empty() {
        return None;
    }
    let hovered = if url.range.contains(&cursor) {
        url
    } else {
        path
    };
    Some(json!({
        "contents": { "kind": "plaintext", "value": message },
        "range": source.range(hovered.range.start, hovered.range.end),
    }))
}

pub(super) fn scene_asset_paths(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let (mut extensions, path, texture) =
        tokens.windows(3).enumerate().find_map(|(index, window)| {
            let [resource, open, path] = window else {
                return None;
            };
            let (extensions, delimiter) = scene_asset_extensions(tokens, index)?;
            (delimiter.contains(&open.text)
                && path.text.starts_with('"')
                && path.blocks_completion(cursor))
            .then_some((extensions, path, resource.text == "@texture-url"))
        })?;
    let spelling = &path.text[1..path.text.len() - usize::from(path.quoted())];
    let offset = cursor - path.range.start - 1;
    let multiple_faces = texture && spelling.contains(';');
    let (prefix, end) = if multiple_faces {
        extensions = xrack_parser::texture_source::CUBE_FACE_EXTENSIONS;
        (
            spelling[..offset].rsplit(';').next()?,
            cursor
                + spelling[offset..]
                    .find(';')
                    .unwrap_or(spelling.len() - offset),
        )
    } else {
        (
            &spelling[..offset],
            path.range.end - usize::from(path.quoted()),
        )
    };
    let (directory, name) = prefix.rsplit_once('/').unwrap_or(("", prefix));
    if prefix.starts_with('/') || prefix.contains([':', '\\']) {
        return Some(Vec::new());
    }
    let directory = workspace.entry.parent()?.join(directory);
    let paths = fs::read_dir(&directory).ok()?;
    let range = source.range(cursor - name.len(), end);
    let mut candidates = BTreeMap::new();
    let mut add = |label: String, kind| {
        let replacement = json!(label).to_string();
        candidates.insert(
            label.clone(),
            json!({
                "label": label,
                "kind": kind,
                "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]},
            }),
        );
        candidates.len() >= 256
    };
    for path in paths.filter_map(Result::ok) {
        let Ok(mut label) = path.file_name().into_string() else {
            continue;
        };
        let is_folder = path.path().is_dir();
        if texture
            && !multiple_faces
            && !is_folder
            && label.contains("posx")
            && matches_asset_extension(
                &path.path(),
                xrack_parser::texture_source::CUBE_FACE_EXTENSIONS,
            )
        {
            let pattern = label.replace("posx", "%p");
            if pattern.starts_with(name)
                && let Ok(Some(faces)) = xrack_parser::texture_source::cubemap_paths(&pattern)
                && faces.iter().all(|face| directory.join(face).is_file())
                && add(pattern, 17)
            {
                break;
            }
        }
        if !label.starts_with(name) {
            continue;
        }
        if is_folder {
            label.push('/');
        } else if !matches_asset_extension(&path.path(), extensions) {
            continue;
        }
        if add(label, if is_folder { 19 } else { 17 }) {
            break;
        }
    }
    Some(candidates.into_values().collect())
}

pub(crate) fn import_definition(
    text: &str,
    position: (usize, usize),
    workspace: &Workspace<'_>,
) -> Option<Value> {
    let cursor = Source::new(text).offset_at(position.0, position.1)?;
    let (_, target) = source_links(text, workspace)
        .into_iter()
        .find(|(range, _)| range.start.saturating_sub(1) <= cursor && cursor <= range.end)?;
    let start = json!({"line": 0, "character": 0});
    Some(json!({"uri": target, "range": {"start": start, "end": start}}))
}

pub(crate) fn file_path(uri: &str) -> Option<PathBuf> {
    let encoded = uri.strip_prefix("file://")?;
    let encoded = encoded
        .strip_prefix("localhost")
        .filter(|path| path.starts_with('/'))
        .unwrap_or(encoded);
    if (!cfg!(windows) && !encoded.starts_with('/')) || encoded.contains(['?', '#']) {
        return None;
    }
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut raw = encoded.as_bytes();
    while let [first, rest @ ..] = raw {
        if *first == b'%' {
            let [high, low, tail @ ..] = rest else {
                return None;
            };
            let digit = |byte| char::from(byte).to_digit(16).map(|digit| digit as u8);
            bytes.push(digit(*high)? * 16 + digit(*low)?);
            raw = tail;
        } else {
            bytes.push(*first);
            raw = rest;
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    if path.contains('\0') {
        return None;
    }
    #[cfg(windows)]
    let path = if let Some(local) = path.strip_prefix('/') {
        local.to_owned()
    } else {
        format!(r"\\{}", path.replace('/', "\\"))
    };
    let path = Path::new(&path);
    path.is_absolute().then(|| path.to_owned())
}

pub(super) fn scene_parent_node_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (field.text == "parent-node"
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let row = enclosing_block(tokens, field)?;
    let kind = tokens.get(row.checked_sub(1)?)?.text;
    if xrack_parser::builtins::ItemKind::from_name(kind)
        .is_some_and(xrack_parser::builtins::ItemKind::is_spatial_visual)
    {
        let model = enclosing_block(tokens, row)?;
        if tokens.get(model.checked_sub(1)?)?.text != "Model3D" {
            return None;
        }
        let path = scene_row_asset_with_bindings(tokens, model)?;
        return mesh_node_selector_items(
            source,
            literal,
            cursor,
            &path,
            workspace,
            MeshNodeFilter::All,
        );
    }
    let parent = scene_row_string(tokens, row, "parent").filter(|name| !name.is_empty())?;
    let record = tokens.get(row.checked_sub(1)?)?.text;
    let list = enclosing_array(tokens, row)?;
    let mut depth = 0usize;
    let mut target = None;
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(list + 1)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "[" | "(" => depth += 1,
            "{" => {
                if depth == 0
                    && tokens[index - 1].text == record
                    && scene_row_string(tokens, index, "id").as_deref() == Some(parent.as_str())
                {
                    if target.is_some() {
                        return None;
                    }
                    target = Some(index);
                }
                depth += 1;
            }
            "]" | ")" | "}" if depth == 0 => break,
            "]" | ")" | "}" => depth -= 1,
            _ => {}
        }
    }
    let target = target.filter(|target| *target != row)?;
    let path = scene_row_asset_with_bindings(tokens, target)?;
    mesh_node_selector_items(
        source,
        literal,
        cursor,
        &path,
        workspace,
        MeshNodeFilter::All,
    )
}

fn scene_row_asset_with_bindings(tokens: &[Token<'_>], row: usize) -> Option<String> {
    let referenced_asset = |field| {
        let start = literal_field_value(tokens, row, field)?;
        let [owner, dot, member, end] = tokens.get(start..start + 4)? else {
            return None;
        };
        if dot.text != "." || !matches!(end.text, "," | "}" | ";") {
            return None;
        }
        scene_mesh_expression_path(tokens, row, &[owner, dot, member])
    };
    referenced_asset("mesh-asset")
        .or_else(|| scene_row_asset(tokens, row))
        .or_else(|| referenced_asset("mesh"))
}

fn animation_source_path(tokens: &[Token<'_>], row: usize) -> Option<String> {
    let binding = |name| {
        let value = literal_field_value(tokens, row, name)?;
        let end = tokens[value..].iter().position(|token| token.text == ";")?;
        Some(tokens[value..value + end].iter().collect::<Vec<_>>())
    };
    match binding("source").as_deref() {
        None => scene_mesh_expression_path(tokens, row, &binding("asset")?),
        Some([empty]) if empty.text == r#""""# => {
            scene_mesh_expression_path(tokens, row, &binding("asset")?)
        }
        Some(value) => scene_mesh_expression_path(tokens, row, value),
    }
}

// Follow the direct sample binding rather than using the first mesh in the
// document. A character may have several unrelated animation controllers.
pub(super) fn blend_point_clip_values(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let end = tokens.partition_point(|t| t.range.start < cursor);
    let [field, colon, literal] = tokens.get(end.checked_sub(3)?..end)? else {
        return None;
    };
    if field.text != "clip"
        || colon.text != ":"
        || !literal.text.starts_with('"')
        || !literal.blocks_completion(cursor)
    {
        return None;
    }
    let point = enclosing_block(tokens, end - 3)?;
    let array = enclosing_array(tokens, point)?;
    let [receiver, dot, call, open] = tokens.get(array.checked_sub(4)?..array)? else {
        return None;
    };
    if dot.text != "." || call.text != "configure" || open.text != "(" {
        return None;
    }
    let imports = workspace.import_targets(tokens);
    let point_type = imports.get(tokens.get(point.checked_sub(1)?)?.text)?;
    let (space, adapter, binding, output) = match point_type.name.as_str() {
        "AnimationBlendPoint2D" => (
            "AnimationBlendSpace2D",
            "AnimationBlendPose3D",
            "sample",
            "sample",
        ),
        "AnimationBlendPoint1D" => (
            "AnimationBlendSpace1D",
            "AnimationBlendRootMotion3D",
            "step",
            "last-step",
        ),
        _ => return None,
    };
    let code = tokens.iter().filter(|t| t.code()).collect::<Vec<_>>();
    let index = Index::new(&code, text.len());
    let scope = index.scope_at(cursor);
    let owner = index.named_element(scope, receiver.text)?;
    let Role::Element { kind, .. } = index.scopes[owner].role else {
        return None;
    };
    let controller = imports.get(kind)?;
    if controller.name != space || point_type.file != controller.file {
        return None;
    }
    let component = index.component(owner)?;
    let mut paths = BTreeSet::new();
    for (id, node) in index.scopes.iter().enumerate() {
        let Role::Element { kind, .. } = node.role else {
            continue;
        };
        if !imports.get(kind).is_some_and(|ty| ty.name == adapter)
            || index.component(id) != Some(component)
        {
            continue;
        }
        let row = tokens
            .binary_search_by_key(&node.body, |t| t.range.end)
            .ok()?;
        let Some(at) = literal_field_value(tokens, row, binding) else {
            continue;
        };
        let Some([name, dot, member, stop]) = tokens.get(at..at + 4) else {
            continue;
        };
        if name.text == receiver.text
            && dot.text == "."
            && member.text == output
            && stop.text == ";"
        {
            paths.insert(animation_source_path(tokens, row)?);
        }
    }
    if paths.len() != 1 {
        return None;
    }
    gltf_selector_items(source, literal, cursor, paths.first()?, workspace, false)
}

pub(super) fn animation_player_clip_values(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let [receiver, dot, method, open, literal] = tokens.get(end.checked_sub(5)?..end)? else {
        return None;
    };
    if dot.text != "."
        || !matches!(method.text, "play" | "transition-to")
        || open.text != "("
        || !literal.text.starts_with('"')
        || !literal.blocks_completion(cursor)
    {
        return None;
    }
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, text.len());
    let owner = &index.scopes[index.named_element(index.scope_at(cursor), receiver.text)?];
    let Role::Element { kind, .. } = owner.role else {
        return None;
    };
    if workspace.import_targets(tokens).get(kind)?.name != "AnimationPlayer3D" {
        return None;
    }
    let row = tokens
        .binary_search_by_key(&owner.body, |token| token.range.end)
        .ok()?;
    let path = animation_source_path(tokens, row)?;
    gltf_selector_items(source, literal, cursor, &path, workspace, false)
}

pub(super) fn mesh_asset_query_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: Option<&Workspace<'_>>,
) -> Option<Vec<Value>> {
    let (query, method, asset_comma, argument, literal) = tokens
        .windows(4)
        .enumerate()
        .rev()
        .find_map(|(index, window)| {
            let [namespace, dot, method, open] = window else {
                return None;
            };
            if namespace.text != "Scene3D"
                || dot.text != "."
                || !matches!(
                    method.text,
                    "mesh-node"
                        | "material-map"
                        | "with-material-map"
                        | "without-material-map"
                        | "mesh-node-indices"
                        | "mesh-material-slots"
                        | "mesh-material"
                        | "mesh-animation-duration"
                        | "mesh-animation-node"
                        | "mesh-texture"
                )
                || open.text != "("
                || open.range.end > cursor
            {
                return None;
            }
            let mut depth = 0usize;
            let max_argument = match method.text {
                "mesh-material" => 2,
                "mesh-animation-node" => 3,
                _ => 1,
            };
            let mut asset_comma = None;
            let mut argument = 0;
            for (offset, token) in tokens[index + 4..].iter().enumerate() {
                if token.range.start >= cursor {
                    return None;
                }
                if !token.code() {
                    continue;
                }
                match token.text {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" if depth == 0 => return None,
                    ")" | "]" | "}" => depth -= 1,
                    "," if depth == 0 => {
                        let comma = index + 4 + offset;
                        let first = *asset_comma.get_or_insert(comma);
                        argument += 1;
                        let literal = tokens.get(comma + 1)?;
                        if literal.text.starts_with('"') && literal.blocks_completion(cursor) {
                            return Some((index, method.text, first, argument, literal));
                        }
                        if argument == max_argument {
                            return None;
                        }
                    }
                    _ => {}
                }
            }
            None
        })?;
    if matches!(
        method,
        "material-map" | "with-material-map" | "without-material-map"
    ) {
        return Some(asset_selector_items(
            source,
            literal,
            cursor,
            xrack_parser::builtins::SCENE_MATERIAL_MAP_FIELDS
                .iter()
                .map(|role| (*role).to_owned())
                .collect(),
            "3D material texture role",
        ));
    }
    if method == "mesh-node-indices" {
        let prefix = &literal.text[1..cursor - literal.range.start];
        let range = source.range(
            literal.range.start + 1,
            literal.range.end - usize::from(literal.quoted()),
        );
        return Some(
            ["all", "mesh", "camera", "light"]
                .into_iter()
                .filter(|kind| kind.starts_with(prefix))
                .map(|kind| {
                    json!({
                        "label": kind, "kind": 12, "detail": "glTF node category",
                        "textEdit": {"range": range, "newText": kind},
                    })
                })
                .collect(),
        );
    }
    let arguments: Vec<_> = tokens[query + 4..asset_comma]
        .iter()
        .filter(|token| token.code() || token.quoted())
        .collect();
    let workspace = workspace?;
    let path = scene_mesh_expression_path(tokens, query, &arguments)?;
    match method {
        "mesh-material-slots" => {
            gltf_selector_items(source, literal, cursor, &path, workspace, true)
        }
        "mesh-material" if argument == 2 => {
            gltf_selector_items(source, literal, cursor, &path, workspace, true)
        }
        "mesh-material" => {
            let selectors = if matches_asset_extension(Path::new(&path), &[OBJ_EXTENSION]) {
                obj_metadata(&path, workspace)?
                    .slots()
                    .flat_map(|(selector, name)| {
                        [
                            Some(selector.into_owned()),
                            name.map(|name| {
                                if name.starts_with('#') || name.starts_with("name:") {
                                    format!("name:{name}")
                                } else {
                                    name.to_owned()
                                }
                            }),
                        ]
                        .into_iter()
                        .flatten()
                    })
                    .collect()
            } else {
                let variant = match tokens.get(asset_comma + 2..asset_comma + 4) {
                    Some([comma, variant]) if comma.text == "," => {
                        serde_json::from_str::<String>(variant.text).unwrap_or_default()
                    }
                    _ => String::new(),
                };
                scene_metadata(&path, workspace)?
                    .material_slot_selectors(&variant)
                    .ok()?
            };
            Some(asset_selector_items(
                source,
                literal,
                cursor,
                selectors,
                "Source material slot",
            ))
        }
        "mesh-animation-duration" | "mesh-animation-node" if argument == 1 => {
            gltf_selector_items(source, literal, cursor, &path, workspace, false)
        }
        "mesh-animation-node" if argument == 2 => None,
        "mesh-texture" => {
            let metadata = scene_metadata(&path, workspace)?;
            let mut selectors = metadata.texture_selectors();
            if literal.text.starts_with("\"#") {
                selectors = (0..selectors.len())
                    .map(|index| format!("#{index}"))
                    .collect();
            }
            Some(asset_selector_items(
                source,
                literal,
                cursor,
                selectors,
                "glTF texture",
            ))
        }
        _ => mesh_node_selector_items(
            source,
            literal,
            cursor,
            &path,
            workspace,
            MeshNodeFilter::All,
        ),
    }
}

fn scene_mesh_expression_path(
    tokens: &[Token<'_>],
    context: usize,
    arguments: &[&Token<'_>],
) -> Option<String> {
    Some(match arguments {
        [url, open, path, .., close]
            if url.text == "@mesh-url" && open.text == "(" && close.text == ")" =>
        {
            serde_json::from_str(path.text).ok()?
        }
        [loader, dot, field] if dot.text == "." => {
            let mut root = enclosing_block(tokens, context)?;
            while let Some(parent) = enclosing_block(tokens, root) {
                root = parent;
            }
            let members = &tokens[root + 1..];
            let end = members
                .iter()
                .scan(0usize, |depth, token| {
                    let state = *depth;
                    if token.code() {
                        match token.text {
                            "{" => *depth += 1,
                            "}" if *depth == 0 => return None,
                            "}" => *depth -= 1,
                            _ => {}
                        }
                    }
                    Some(state)
                })
                .collect::<Vec<_>>();
            if loader.text == "root" {
                members.windows(5).enumerate().find_map(|(index, window)| {
                    let [name, colon, url, open, path] = window else {
                        return None;
                    };
                    (end.get(index) == Some(&0)
                        && name.text == field.text
                        && matches!(colon.text, ":" | "<-")
                        && url.text == "@mesh-url"
                        && open.text == "("
                        && path.quoted())
                    .then(|| serde_json::from_str(path.text).ok())
                    .flatten()
                })?
            } else if field.text == "asset" {
                let open = members.windows(4).enumerate().find_map(|(index, window)| {
                    let [name, declare, kind, open] = window else {
                        return None;
                    };
                    (end.get(index) == Some(&0)
                        && name.text == loader.text
                        && declare.text == ":="
                        && kind.text == "MeshLoader3D"
                        && open.text == "{")
                        .then_some(index + 3)
                })?;
                members[open + 1..]
                    .windows(3)
                    .enumerate()
                    .find_map(|(relative, window)| {
                        let [property, colon, path] = window else {
                            return None;
                        };
                        let index = open + relative + 1;
                        (end.get(index) == Some(&1)
                            && enclosing_block(members, index) == Some(open)
                            && property.text == "source"
                            && matches!(colon.text, ":" | "<-")
                            && path.quoted())
                        .then(|| serde_json::from_str(path.text).ok())
                        .flatten()
                    })?
            } else {
                return None;
            }
        }
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum MeshNodeFilter {
    All,
    Camera,
    Light,
}

fn mesh_node_selector_items(
    source: &Source<'_>,
    literal: &Token<'_>,
    cursor: usize,
    path: &str,
    workspace: &Workspace<'_>,
    filter: MeshNodeFilter,
) -> Option<Vec<Value>> {
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let metadata = scene_metadata(path, workspace)?;
    let nodes = metadata.scene_node_addresses().ok()?;
    let mut labels: BTreeMap<String, Option<(&str, bool)>> = BTreeMap::new();
    for node in nodes {
        let accepted = match filter {
            MeshNodeFilter::All => true,
            MeshNodeFilter::Camera => node.has_camera,
            MeshNodeFilter::Light => node.has_light,
        };
        let detail = match filter {
            MeshNodeFilter::Camera => "glTF camera node",
            MeshNodeFilter::Light => "glTF light node",
            MeshNodeFilter::All => match (node.has_mesh, node.has_camera, node.has_light) {
                (true, _, _) => "glTF mesh node",
                (_, true, _) => "glTF camera node",
                (_, _, true) => "glTF light node",
                _ => "glTF transform node",
            },
        };
        let name = if node.name.starts_with(['#', '/']) {
            ""
        } else {
            node.name
        };
        for label in [name.to_owned(), node.path, format!("#{}", node.source)] {
            if !label.is_empty() && label.starts_with(prefix) {
                labels
                    .entry(label)
                    .and_modify(|detail| *detail = None)
                    .or_insert(Some((detail, accepted)));
            }
        }
    }
    Some(
        labels
            .into_iter()
            .filter_map(|(label, detail)| {
                let (detail, accepted) = detail?;
                if !accepted {
                    return None;
                }
                let replacement = json!(label).to_string();
                Some(json!({
                    "label": label, "kind": 12, "detail": detail,
                    "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]},
                }))
            })
            .take(256)
            .collect(),
    )
}
