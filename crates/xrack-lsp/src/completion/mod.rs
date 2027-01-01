mod arguments;
mod candidates;
mod context;
mod inference;
mod qualified_names;
mod scopes;
mod suggestions;

use arguments::{
    asset_options, loader_item_types, shortcut_values, suggest_position_child_argument,
};
pub(crate) use candidates::import_fixes;
use candidates::{
    after_binding_line, full_width_assignment, handler_id_edit, import_edit, import_names,
    member_head,
};
use context::{
    anchor_completion_allowed, child_types, expected_type, expected_value_type, numeric_unit,
    statement_head, view_clause,
};
pub(crate) use context::{game_literal_trigger, import_path_trigger, view_child_trigger};
use inference::{collection_members, property_type, read_type, split_types, type_spelling};
use qualified_names::{add_state_properties, qualified};
use suggestions::suggest;

mod builtin;
mod imports;
mod index_cache;
mod stack_routes;
mod state_machine;
mod symbols;
mod workspace_index;

use crate::{
    analysis::Source,
    catalog,
    editor_tokens::{self, Token, name},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::PathBuf,
};
use xrack_ir::semantic::{
    content_viewport, control_alias_type, is_builtin, layout_item_property, nonvisual_element,
    state_property, supports_linked_action,
};
use xrack_parser::{ast::Type, builtins};

pub(crate) use imports::{Workspace, document_links, file_path, import_definition};
pub(crate) use imports::{scene_object_source, scene_object_source_at, scene_section_source};
pub(crate) use symbols::{legend, query, signature_help};
pub(crate) use workspace_index::{BackgroundIndex, Index as WorkspaceIndex};

fn completion_type_name(ty: &Type) -> std::borrow::Cow<'static, str> {
    match ty {
        Type::StringList => "[string]".into(),
        _ => ty.name(),
    }
}

fn declared_slots(code: &[&Token<'_>], body: Range<usize>) -> BTreeSet<String> {
    let start = code.partition_point(|token| token.range.start < body.start);
    let end = code.partition_point(|token| token.range.end <= body.end);
    code.get(start..end)
        .unwrap_or_default()
        .windows(3)
        .filter(|marker| marker[0].text == "@slot" && marker[1].text == "(" && name(marker[2].text))
        .map(|marker| marker[2].text.to_owned())
        .collect()
}

const CLASS: u32 = 7;
const FIELD: u32 = 5;
const FUNCTION: u32 = 3;
const KEYWORD: u32 = 14;
const PROPERTY: u32 = 10;
const VARIABLE: u32 = 6;
pub(crate) const SNIPPET: u32 = 15;
const ENUM: u32 = 13;
const ENUM_MEMBER: u32 = 20;
const STRUCT: u32 = 22;

#[derive(Clone, Copy)]
enum Role<'a> {
    File,
    Component {
        name: &'a str,
        base: &'a str,
        exported: bool,
    },
    Element {
        kind: &'a str,
        id: Option<&'a str>,
    },
    Record {
        name: &'a str,
        exported: bool,
    },
    RecordValue(&'a str),
    Handler,
    StatementBlock,
    ViewBlock,
    ExpressionBlock,
    Animation,
    States,
    State,
    StateTransition,
    Import,
    Block,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Member {
    name: String,
    ty: Option<Type>,
    visibility: String,
    kind: u32,
    is_callback: bool,
    #[serde(default)]
    is_signal: bool,
    #[serde(default)]
    pure: bool,
    range: Range<usize>,
    file: Option<PathBuf>,
    type_file: Option<PathBuf>,
    parameters: Vec<Type>,
    parameter_labels: Vec<String>,
    return_label: Option<String>,
    callback_alias: Option<String>,
}

impl Member {
    fn signature(&self, name: &str) -> String {
        let mut label = format!("{name}({})", self.parameter_labels.join(", "));
        if let Some(result) = &self.return_label {
            label.push_str(" -> ");
            label.push_str(result);
        }
        label
    }
}

struct Scope<'a> {
    role: Role<'a>,
    parent: usize,
    header: Range<usize>,
    body: usize,
    close: usize,
    statement: usize,
    brackets: usize,
    members: Vec<Member>,
    repeat_model: Vec<&'a str>,
}

struct Index<'a> {
    scopes: Vec<Scope<'a>>,
    imports: Vec<&'a str>,
    combo_models: BTreeMap<usize, ComboModelHint<'a>>,
    value_navigation: BTreeSet<usize>,
    non_exclusive: BTreeSet<usize>,
    handler_names: BTreeMap<usize, &'a str>,
    action_links: BTreeSet<usize>,
    writable_styled_content: BTreeSet<usize>,
    bound: BTreeMap<usize, BTreeMap<&'a str, usize>>,
    handled: BTreeMap<usize, BTreeMap<&'a str, usize>>,
    choice_roles: BTreeMap<(usize, &'a str), String>,
    imported_members: BTreeMap<String, Vec<Member>>,
    imported_bases: BTreeMap<String, builtins::ItemKind>,
    imported_globals: BTreeSet<String>,
    imported_record: Option<(&'a str, Vec<Member>)>,
}

enum ComboModelHint<'a> {
    Reference(Option<&'a str>, &'a str),
    RecordLiteral(&'a str),
    Strings,
    Unresolved,
}

#[derive(Default)]
struct CallbackSignature {
    parameters: Vec<Type>,
    labels: Vec<String>,
    result: Option<String>,
    alias: Option<String>,
}

struct Items<'a> {
    prefix: &'a str,
    range: Value,
    seen: BTreeSet<String>,
    seen_handlers: BTreeSet<String>,
    values: Vec<Value>,
    import_kind: Option<u32>,
    member_body: bool,
    property_snippet: bool,
    handler_snippet: bool,
    handler_id_edit: Option<Value>,
    element_snippet: bool,
    expected_value: Option<Type>,
}

#[cfg(test)]
pub(crate) fn complete(
    text: &str,
    line: usize,
    character: usize,
    workspace: Option<&Workspace<'_>>,
) -> Vec<Value> {
    complete_with_imports(text, line, character, workspace, |_, _| Vec::new())
}

pub(crate) fn complete_with_imports(
    text: &str,
    line: usize,
    character: usize,
    workspace: Option<&Workspace<'_>>,
    exports: impl FnOnce(&str, u32) -> Vec<(String, String)>,
) -> Vec<Value> {
    let source = Source::new(text);
    let Some(cursor) = source.offset_at(line, character) else {
        return vec![];
    };
    let tokens = editor_tokens::scan(text);
    if let Some(items) =
        workspace.and_then(|ws| imports::actor::complete(&source, &tokens, cursor, ws))
    {
        return items;
    }
    if let Some(path) = imports::module_import_at(&tokens, cursor) {
        return workspace.map_or_else(Vec::new, |workspace| {
            imports::module_import_paths(&source, path, cursor, workspace)
        });
    }
    if let Some(items) = loader_item_types(text, &source, &tokens, cursor) {
        return items;
    }
    if let Some(items) = asset_options(text, &source, &tokens, cursor) {
        return items;
    }
    if let Some(items) = workspace
        .and_then(|workspace| imports::capture_constant_values(&source, &tokens, cursor, workspace))
    {
        return items;
    }
    if let Some(kinds) = imports::scene_string_options(&source, &tokens, cursor, text.len()) {
        return kinds;
    }
    if let Some(slots) = imports::scene_uv_slots(&source, &tokens, cursor) {
        return slots;
    }
    if let Some(models) = imports::capture_model_values(&source, &tokens, cursor) {
        return models;
    }
    if let Some(items) = imports::scene_item_texture_values(&source, &tokens, cursor, text.len()) {
        return items;
    }
    if let Some(items) = imports::scene_effect_buffer_values(&source, &tokens, cursor) {
        return items;
    }
    if let Some(scopes) = imports::scene_light_scope_values(&source, &tokens, cursor) {
        return scopes;
    }
    if let Some(nodes) = imports::particle_scene_shape_values(&source, &tokens, cursor) {
        return nodes;
    }
    if let Some(nodes) = imports::model_blend_node_values(&source, &tokens, cursor) {
        return nodes;
    }
    if let Some(planes) = imports::reflection_plane_values(&source, &tokens, cursor) {
        return planes;
    }
    if let Some(receivers) = imports::decal_target_values(&source, &tokens, cursor) {
        return receivers;
    }
    if let Some(paths) = imports::path_target_values(&source, &tokens, cursor) {
        return paths;
    }
    if let Some(nodes) = imports::look_at_node_values(&source, &tokens, cursor) {
        return nodes;
    }
    if let Some(nodes) = imports::skin_joint_values(&source, &tokens, cursor) {
        return nodes;
    }
    if let Some(references) = imports::scene_instance_reference_values(&source, &tokens, cursor) {
        return references;
    }
    if let Some(paths) = workspace
        .and_then(|workspace| imports::scene_asset_paths(&source, &tokens, cursor, workspace))
    {
        return paths;
    }
    if let Some(groups) = imports::scene_particle_group_values(&source, &tokens, cursor) {
        return groups;
    }
    if let Some(emitters) = imports::scene_particle_emitter_values(&source, &tokens, cursor) {
        return emitters;
    }
    if let Some(nodes) = imports::scene_attachment_values(&source, &tokens, cursor, workspace) {
        return nodes;
    }
    if let Some(nodes) = workspace.and_then(|workspace| {
        imports::scene_parent_node_values(&source, &tokens, cursor, workspace)
    }) {
        return nodes;
    }
    if let Some(clips) = workspace.and_then(|workspace| {
        imports::resource_values(text, &source, &tokens, cursor, workspace)
            .or_else(|| {
                imports::animation_player_clip_values(text, &source, &tokens, cursor, workspace)
            })
            .or_else(|| imports::blend_point_clip_values(text, &source, &tokens, cursor, workspace))
    }) {
        return clips;
    }
    if let Some(selectors) = imports::mesh_asset_query_values(&source, &tokens, cursor, workspace) {
        return selectors;
    }
    if let Some(slots) = imports::scene_material_slot_values(&source, &tokens, cursor, workspace) {
        return slots;
    }
    if let Some(clips) = imports::scene_asset_selector_values(&source, &tokens, cursor, workspace) {
        return clips;
    }
    if let Some(models) = imports::lod_model_values(&source, &tokens, cursor) {
        return models;
    }
    if let Some(cameras) = imports::scene_camera_values(&source, &tokens, cursor, workspace) {
        return cameras;
    }
    let code: Vec<_> = tokens.iter().filter(|t| t.code()).collect();
    if let Some(values) = shortcut_values(text, &source, &tokens, &code, cursor) {
        return values;
    }
    if let Some(routes) = stack_routes::complete(text, &source, &tokens, &code, cursor) {
        return routes;
    }
    if let Some(items) = state_machine::complete(text, &source, &tokens, &code, cursor) {
        return items;
    }
    if tokens.iter().any(|t| t.blocks_completion(cursor)) {
        return vec![];
    }
    let prefix = code.iter().find(|t| {
        (name(t.text) || t.text.starts_with('@'))
            && t.range.start <= cursor
            && cursor <= t.range.end
    });
    let start = prefix.map_or(cursor, |t| t.range.start);
    let end = prefix.map_or(cursor, |t| t.range.end);
    let mut items = Items {
        prefix: &text[start..cursor],
        range: source.range(start, end),
        seen: BTreeSet::new(),
        seen_handlers: BTreeSet::new(),
        values: vec![],
        import_kind: None,
        member_body: false,
        property_snippet: false,
        handler_snippet: false,
        handler_id_edit: None,
        element_snippet: false,
        expected_value: None,
    };
    let mut index = Index::build(&code, text.len(), Some((text, &tokens)));
    let scope = index.scope_at(cursor);
    // Replacing a declaration may keep the same name. Other declarations still conflict.
    for occupied in [&mut index.bound, &mut index.handled] {
        if let Some(entries) = occupied.get_mut(&scope) {
            entries.retain(|_, position| *position != start);
        }
    }
    if matches!(index.scopes[scope].role, Role::Import)
        && let Some(symbols) =
            workspace.and_then(|workspace| workspace.import_symbols(&tokens, cursor))
    {
        for (symbol, kind) in symbols {
            let detail = match kind {
                STRUCT => "exported record",
                ENUM => "exported enum",
                _ => "exported component",
            };
            items.add(&symbol, kind, detail);
        }
        return items.values;
    }
    let prior = &code[..code.partition_point(|t| t.range.end <= start)];
    if let [.., type_name, separator] = prior
        && separator.text == "::"
    {
        if let Some(declaration) = code.windows(3).position(|tokens| {
            tokens[0].text == "enum" && tokens[1].text == type_name.text && tokens[2].text == "{"
        }) {
            for variant in imports::enum_members(&code[declaration + 3..]) {
                items.add(variant.text, ENUM_MEMBER, type_name.text);
            }
            return items.values;
        }
        if let Some(variants) =
            workspace.and_then(|workspace| workspace.imported_enum(&tokens, type_name.text))
        {
            for variant in variants {
                items.add(&variant, ENUM_MEMBER, type_name.text);
            }
            return items.values;
        }
    }
    if scope != 0 {
        if let Some(workspace) = workspace
            && !index.imports.is_empty()
        {
            let record = match index.scopes[scope].role {
                Role::RecordValue(alias) => Some(alias),
                _ => None,
            };
            let (members, globals, bases, fields) = workspace.imported_members(&tokens, record);
            index.imported_members = members;
            index.imported_globals = globals;
            index.imported_bases = bases;
            index.imported_record = record.zip(fields);
        }
        index.infer_repeat_items(&code, false);
        index.infer_choice_roles(&tokens);
        index.infer_handler_parameters(&code);
        if matches!(
            index.scopes[scope].role,
            Role::Handler | Role::StatementBlock
        ) {
            index.infer_local_bindings(scope, prior, &mut items);
        }
        index.infer_repeat_items(&code, true);
    }
    let head = statement_head(prior);
    let role = index.scopes[scope].role;
    let head = member_head(text, &tokens, head, start, role);
    if let Some(unit) = numeric_unit(&source, &code, cursor, &index, scope) {
        return vec![unit];
    }
    items.member_body =
        head.is_empty() && matches!(role, Role::Component { .. } | Role::Element { .. });
    let following = code[code.partition_point(|token| token.range.start < end)..].first();
    items.property_snippet = items.member_body
        && following.is_none_or(|token| {
            token.text == "}"
                || !matches!(
                    token.text,
                    ":" | "：" | "<-" | "<->" | ";" | "{" | "(" | "=>"
                ) && text[end..token.range.start].contains(['\n', '\r'])
        });
    // A name edit in an existing handler should leave its parameters and body intact.
    items.handler_snippet = items.member_body
        && following
            .is_none_or(|token| !matches!(token.text, "(" | "=>" | ":" | "<-" | "<->" | ";" | "{"));
    if items.handler_snippet {
        items.handler_id_edit = handler_id_edit(&index, scope, &code, &source);
    }
    if matches!(head, [keyword] if keyword.text == "slot")
        && let Role::Element { kind, .. } = role
    {
        let mut component = kind;
        let mut visited = BTreeSet::new();
        let mut slots = BTreeSet::new();
        while visited.insert(component) {
            if let Some(declaration) = index.declared_component(component) {
                let declaration = &index.scopes[declaration];
                slots.extend(declared_slots(&code, declaration.body..declaration.close));
                let Role::Component { base, .. } = declaration.role else {
                    break;
                };
                component = base;
            } else {
                if let Some(workspace) = workspace {
                    slots.extend(workspace.imported_slots(&tokens, component));
                }
                break;
            }
        }
        for slot in slots {
            items.add(&slot, PROPERTY, "named component slot");
        }
        return items.values;
    }
    if let Some(close) = prior.last().filter(|token| token.text == "}")
        && index.scopes.iter().any(|branch| {
            matches!(branch.role, Role::StatementBlock)
                && branch.parent == scope
                && branch.close == close.range.start
                && matches!(&code[branch.header.clone()], [first, rest @ ..]
                    if first.text == "if" || first.text == "else"
                        && rest.first().is_some_and(|token| token.text == "if"))
        })
    {
        items.add("else", KEYWORD, "XRack conditional branch");
    }
    if suggest_position_child_argument(&index, scope, prior, &mut items) {
        return items.values;
    }
    if !matches!(prior.last().map(|token| token.text), Some(".")) {
        let expected = symbols::active_calls(prior.iter().copied())
            .find_map(|(callee, active)| {
                // Parentheses around an argument do not introduce a call.
                if !name(prior[callee].text) {
                    return None;
                }
                Some(
                    index
                        .builtin_receiver(scope, prior, callee)
                        .and_then(|receiver| builtins::function(receiver, prior[callee].text))
                        .and_then(|function| function.parameters.get(active))
                        .and_then(|parameter| parameter.expected),
                )
            })
            .flatten();
        if let Some(ty) = expected.filter(|ty| !ty.enum_variants().is_empty())
            && let Ok(Value::String(name)) = serde_json::to_value(ty)
        {
            items.add(&name, ENUM, "expected enum");
        }
    }
    if scope == 0
        && prior.last().is_some_and(|token| {
            token.text == "}"
                && index.scopes.iter().any(|scope| {
                    matches!(scope.role, Role::Import) && scope.close == token.range.start
                })
        })
    {
        items.add("from", KEYWORD, "import path");
    } else {
        suggest(
            &index,
            scope,
            head,
            &mut items,
            workspace.map(|workspace| (workspace, tokens.as_slice())),
        );
    }
    if let Some(kind) = items
        .import_kind
        .filter(|_| !items.prefix.is_empty() && workspace.is_some())
    {
        let occupied = import_names(&index);
        for (label, path) in exports(items.prefix, kind) {
            if items.seen.contains(&label)
                || occupied.contains(&xrack_ir::semantic::rust_name(&label))
            {
                continue;
            }
            let edit = import_edit(&source, text, &tokens, &label, &path);
            items.values.push(json!({
                "label": label, "kind": kind, "detail": format!("Auto import from {path}"),
                "textEdit": { "range": items.range, "newText": label },
                "sortText": format!("1:{label}"),
                "additionalTextEdits": [edit],
            }));
        }
    }
    if !items.prefix.is_empty()
        && code[code.partition_point(|token| token.range.start < end)..]
            .first()
            .is_none_or(|token| token.text == "}")
    {
        if scope == 0 && items.seen.contains("component") {
            items.snippet(
                "component",
                "component … inherits …",
                "component ${1:Name} inherits ${2:Window} {\n\t$0\n}",
                None,
            );
        }
        if items.element_snippet {
            let elements: Vec<_> = items
                .values
                .iter()
                .filter(|item| item["kind"] == CLASS)
                .filter_map(|item| {
                    Some((
                        item["label"].as_str()?.to_owned(),
                        item.get("additionalTextEdits").cloned(),
                    ))
                })
                .collect();
            for (element, edits) in elements {
                items.snippet(
                    &element,
                    &format!("{element} {{ … }}"),
                    &format!("{element} {{\n\t$0\n}}"),
                    edits,
                );
            }
        }
    }
    if matches!(role, Role::Component { .. } | Role::Element { .. })
        && let Some(colon) = full_width_assignment(head)
    {
        let edit = json!({
            "range": source.range(colon.range.start, colon.range.end),
            "newText": ":",
        });
        for item in &mut items.values {
            if let Some(edits) = item["additionalTextEdits"].as_array_mut() {
                edits.push(edit.clone());
            } else {
                item["additionalTextEdits"] = json!([edit]);
            }
        }
    }
    if items.expected_value.is_some() {
        items
            .values
            .sort_by(|a, b| a["sortText"].as_str().cmp(&b["sortText"].as_str()));
    }
    items.values
}

#[derive(Clone, Copy)]
enum ViewClause {
    Conditional,
    Repeated,
}

#[cfg(test)]
mod tests;
