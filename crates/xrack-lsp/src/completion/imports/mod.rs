use crate::analysis::Source;
use crate::completion::{CLASS, ENUM, Index, Member, Role, STRUCT, declared_slots};
use crate::editor_tokens::{self, Token, name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Range,
    path::{Path, PathBuf},
};

pub(super) use xrack_ir::modules::normalize_source_path as normalize;
use xrack_parser::builtins;

pub(super) mod actor;
mod animation;
mod animation_graph;
mod assets;
mod cameras;
mod captures;
mod clips;
mod context;
mod curves;
mod edit_records;
mod hover;
mod ik;
mod instances;
mod joint_map;
mod materials;
mod meshes;
mod metadata;
mod options;
mod references;
mod retarget;
mod rows;
mod sources;
mod targets;
mod textures;
mod world;
pub(super) use animation::{
    animation_player_clip_values, blend_point_clip_values, bone_definition,
};
use assets::scene_asset_extensions;
pub(super) use assets::{scene_asset_paths, scene_asset_selector_values};
pub(super) use cameras::{
    lod_camera_definition, lod_model_definition, lod_model_values, scene_camera_values,
};
pub(super) use captures::{
    capture_constant_definition, capture_constant_values, capture_output_definition,
    input_capture_definition, published_capture_output_definition,
};
pub(super) use clips::{resource_definition, resource_values};
pub(super) use hover::mesh_asset_hover;
pub(super) use instances::{
    scene_instance_reference_values, spatial_instance_reference_definition,
};
pub(super) use materials::scene_material_slot_values;
pub(super) use meshes::mesh_asset_query_values;
pub(super) use metadata::ktx_texture_hover;
use metadata::matches_asset_extension;
pub(super) use options::{scene_string_options, scene_uv_slots};
pub(super) use references::{
    capture_model_definition, capture_model_values, look_at_node_definition, look_at_node_values,
    model_blend_node_definition, model_blend_node_values, particle_scene_shape_definition,
    particle_scene_shape_values, scene_attachment_definition, scene_attachment_values,
    scene_parent_node_values, scene_particle_emitter_definition, scene_particle_emitter_values,
    scene_particle_group_values,
};
pub(crate) use sources::{scene_object_source, scene_object_source_at, scene_section_source};
pub(super) use targets::{
    decal_target_definition, decal_target_values, path_target_definition, path_target_values,
    reflection_plane_definition, reflection_plane_values, scene_light_scope_definition,
    scene_light_scope_values, skin_joint_definition, skin_joint_values,
};
pub(super) use textures::{scene_effect_buffer_values, scene_item_texture_values};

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
        if xrack_ir::game_module::is_kit(path) {
            let Ok(generated) = xrack_ir::game_module::source(text) else {
                return Self::default();
            };
            let mut module =
                Self::from_tokens(path, &editor_tokens::scan(&generated), generated.len());
            // Definitions should point to the declaration in the user's JSON,
            // never offsets inside the generated XR interface.
            let mut keys = BTreeMap::new();
            let tokens = editor_tokens::scan(text);
            let mut in_resources = false;
            let mut depth = 0;
            for window in tokens.windows(2) {
                let t = &window[0];
                match t.text {
                    "{" => depth += 1,
                    "}" => {
                        depth -= 1;
                        if depth == 1 {
                            in_resources = false;
                        }
                    }
                    _ if t.quoted() && window[1].text == ":" => {
                        let key = t.text.trim_matches('"');
                        if depth == 1 && key == "resources" {
                            in_resources = true;
                        }
                        if key == "resources" || in_resources {
                            let name = key.replace("::", "__").replace('.', "_");
                            keys.entry(name)
                                .or_insert(t.range.start + 1..t.range.end - 1);
                        }
                    }
                    _ => {}
                }
            }
            let base = keys.get("resources").cloned().unwrap_or_default();
            for group in module.components.values_mut() {
                group.range = base.clone();
                for prop in &mut group.members {
                    prop.range = keys.get(&prop.name).unwrap_or(&base).clone();
                }
            }
            for record in module.records.values_mut() {
                record.range = base.clone();
                for field in &mut record.fields {
                    field.range = keys.get(&field.name).unwrap_or(&base).clone();
                }
            }
            return module;
        }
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
    if parent.is_empty()
        && let Ok(aliases) = xrack_ir::modules::project_imports_with(&workspace.entry, |p| {
            workspace.import_source_exists(p)
        })
    {
        for alias in aliases.keys() {
            add(alias, false);
        }
    }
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
                    && (xrack_ir::game_module::is_kit(&path)
                        || path.extension().is_some_and(|ext| ext == "xr")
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
                    if folder
                        || xrack_ir::game_module::is_kit(path)
                        || path.extension().is_some_and(|ext| ext == "xr")
                    {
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
        None if xrack_ir::game_module::is_kit(&requested)
            || requested.extension().is_some_and(|ext| ext == "xr") =>
        {
            Some(requested)
        }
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
