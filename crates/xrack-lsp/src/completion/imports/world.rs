//! Scene and prefab identities are scoped to a named GameWorld. A lookup of
//! "cell" resolves through the placement's actual prefab in the open library.
use super::{
    Target, Workspace,
    edit_records::{Context, Document, Name, body},
    rows::{literal_field_value, literal_scene_rows},
};
use crate::{
    completion::{Index, Role},
    editor_tokens::Token,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[derive(Serialize)]
struct Prefab {
    #[serde(flatten)]
    id: Name,
    parts: Vec<Name>,
}
#[derive(Serialize)]
struct Placement {
    #[serde(flatten)]
    id: Name,
    prefab: String,
}

fn name(doc: &Document<'_>, token: &Token<'_>) -> Option<Name> {
    let name = serde_json::from_str::<String>(token.text).ok()?;
    Some(Name {
        name,
        range: doc.source.range(token.range.start + 1, token.range.end - 1),
    })
}

fn field(doc: &Document<'_>, row: usize, key: &str) -> Option<Name> {
    let index = literal_field_value(&doc.tokens, row, key)?;
    if !matches!(doc.tokens.get(index + 1)?.text, "," | "}") {
        return None;
    }
    name(doc, doc.tokens.get(index)?)
}

fn prefabs(
    doc: &Document<'_>,
    open: usize,
    property: &str,
    module: &Path,
    imports: &BTreeMap<String, Target>,
) -> Option<Vec<Prefab>> {
    let mut result = Vec::new();
    for row in literal_scene_rows(&doc.tokens, open, property) {
        let kind = imports.get(doc.tokens[row - 1].text)?;
        if kind.file != module || kind.name != "GamePrefab" {
            return None;
        }
        let mut parts = Vec::new();
        for part in literal_scene_rows(&doc.tokens, row, "parts") {
            let ty = imports.get(doc.tokens[part - 1].text)?;
            if ty.file != module || ty.name != "PrefabPart" {
                return None;
            }
            parts.push(field(doc, part, "id")?);
        }
        result.push(Prefab {
            id: field(doc, row, "id")?,
            parts,
        });
    }
    Some(result)
}
fn placements(
    doc: &Document<'_>,
    open: usize,
    property: &str,
    module: &Path,
    imports: &BTreeMap<String, Target>,
) -> Option<Vec<Placement>> {
    let mut result = Vec::new();
    for row in literal_scene_rows(&doc.tokens, open, property) {
        let ty = imports.get(doc.tokens[row - 1].text)?;
        if ty.file != module || ty.name != "WorldPlacement" {
            return None;
        }
        result.push(Placement {
            id: field(doc, row, "id")?,
            prefab: field(doc, row, "prefab")?.name,
        });
    }
    Some(result)
}
fn rooms(
    doc: &Document<'_>,
    open: usize,
    property: &str,
    _: &Path,
    _: &BTreeMap<String, Target>,
) -> Option<Vec<Name>> {
    let first = literal_field_value(&doc.tokens, open, property)?;
    if doc.tokens.get(first)?.text != "[" {
        return None;
    }
    let mut result = Vec::new();
    for token in &doc.tokens[first + 1..] {
        if token.text == "]" {
            return Some(result);
        }
        if token.text != "," {
            result.push(name(doc, token)?);
        }
    }
    None
}

pub(super) fn reference(
    text: &str,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<(String, Vec<Name>, &'static str)> {
    if !text.contains("GameWorld") && !text.contains("PrefabPart") {
        return None;
    }
    let current = tokens
        .iter()
        .position(|t| t.blocks_completion(cursor) && t.text.starts_with('"'))?;
    if tokens[current + 1..]
        .iter()
        .find(|t| t.code())
        .is_some_and(|t| !matches!(t.text, "," | ")" | "}" | ";"))
    {
        return None;
    }
    let prefix = tokens[..current]
        .iter()
        .filter(|t| t.code() || t.quoted())
        .collect::<Vec<_>>();
    let doc = Document::new(text);
    let code = doc.tokens.iter().filter(|t| t.code()).collect::<Vec<_>>();
    let index = Index::new(&code, text.len());
    let imports = workspace.import_targets(&doc.tokens);
    let ctx = Context {
        document: &doc,
        workspace,
        index: &index,
        imports: &imports,
    };
    let scope = index.scope_at(cursor);
    let (owner, key) = match prefix.as_slice() {
        [.., field_name, colon] if colon.text == ":" && field_name.text == "parent" => {
            // Only earlier siblings in the same prefab can be parents. Read
            // up to the cursor so an unfinished later part cannot break this.
            let part = &index.scopes[scope];
            let prefab = &index.scopes[part.parent];
            let (Role::RecordValue(piece), Role::RecordValue(template)) = (part.role, prefab.role)
            else {
                return None;
            };
            let ty = imports.get(piece)?;
            let kit = imports.get(template)?;
            if ty.name != "PrefabPart" || kit.name != "GamePrefab" || kit.file != ty.file {
                return None;
            }
            let open = body(&doc, prefab.body)?;
            let current = body(&doc, part.body)?;
            let mut names = Vec::new();
            for row in literal_scene_rows(&doc.tokens, open, "parts") {
                if row == current {
                    return Some((workspace.uri(&workspace.entry)?, names, "Prefab parent"));
                }
                let earlier = imports.get(doc.tokens[row - 1].text)?;
                if earlier.name != ty.name || earlier.file != ty.file {
                    return None;
                }
                names.push(field(&doc, row, "id")?);
            }
            return None;
        }
        [.., field, colon] if colon.text == ":" && matches!(field.text, "room" | "prefab") => {
            let Role::RecordValue(class) = index.scopes[scope].role else {
                return None;
            };
            if imports.get(class)?.name != "WorldPlacement" {
                return None;
            }
            let placement = &index.scopes[scope];
            let open = body(&doc, placement.body)?;
            let owner = match &doc.tokens[..open] {
                [.., controller, dot, method, left, _]
                    if dot.text == "." && method.text == "instantiate" && left.text == "(" =>
                {
                    index.named_element(scope, controller.text)?
                }
                _ => placement.parent,
            };
            let Role::Element { kind, .. } = index.scopes[owner].role else {
                return None;
            };
            if imports.get(kind)?.file != imports.get(class)?.file {
                return None;
            }
            (owner, field.text)
        }
        [.., controller, dot, method, l]
            if dot.text == "."
                && l.text == "("
                && matches!(
                    method.text,
                    "start" | "enter" | "has-room" | "find" | "respawn" | "removed"
                ) =>
        {
            (
                index.named_element(scope, controller.text)?,
                if matches!(method.text, "find" | "respawn" | "removed") {
                    "entity"
                } else {
                    "room"
                },
            )
        }
        [.., controller, dot, method, l, first, comma]
            if dot.text == "."
                && method.text == "find"
                && l.text == "("
                && first.quoted()
                && comma.text == "," =>
        {
            let owner = index.named_element(scope, controller.text)?;
            let instance = serde_json::from_str::<String>(first.text).ok()?;
            let (_, items) = ctx.list_source(owner, "GameWorld", "placements", placements)?;
            let item = items.iter().find(|item| item.id.name == instance)?;
            let (uri, assets) = ctx.list_source(owner, "GameWorld", "prefabs", prefabs)?;
            let kit = assets.into_iter().find(|kit| kit.id.name == item.prefab)?;
            return Some((uri, kit.parts, "Prefab part"));
        }
        _ => return None,
    };
    match key {
        "room" => {
            let (uri, list) = ctx.list_source(owner, "GameWorld", "rooms", rooms)?;
            Some((uri, list, "World room"))
        }
        "entity" => {
            let (uri, list) = ctx.list_source(owner, "GameWorld", "placements", placements)?;
            Some((
                uri,
                list.into_iter().map(|v| v.id).collect(),
                "World entity",
            ))
        }
        _ => {
            let (uri, list) = ctx.list_source(owner, "GameWorld", "prefabs", prefabs)?;
            Some((
                uri,
                list.into_iter().map(|v| v.id).collect(),
                "World prefab",
            ))
        }
    }
}

impl Workspace<'_> {
    pub(crate) fn game_worlds(&self, text: &str, version: i64) -> Value {
        let document = Document::new(text);
        let code = document
            .tokens
            .iter()
            .filter(|t| t.code())
            .collect::<Vec<_>>();
        let index = Index::new(&code, text.len());
        let imports = self.import_targets(&document.tokens);
        let ctx = Context {
            workspace: self,
            document: &document,
            index: &index,
            imports: &imports,
        };
        let mut worlds = Vec::new();
        for (i, scope) in index.scopes.iter().enumerate() {
            let Role::Element { kind, id: Some(id) } = scope.role else {
                continue;
            };
            if !imports.get(kind).is_some_and(|v| v.name == "GameWorld") {
                continue;
            }
            let Some(owner) = index.component(i).map(|i| &index.scopes[i]) else {
                continue;
            };
            let Role::Component { name, .. } = owner.role else {
                continue;
            };
            let (kit, assets) = ctx
                .list_source(i, "GameWorld", "prefabs", prefabs)
                .unwrap_or_default();
            let (scene, instances) = ctx
                .list_source(i, "GameWorld", "placements", placements)
                .unwrap_or_default();
            let range = document.source.range(
                code[scope.header.start].range.start,
                scope.close.min(text.len()),
            );
            worlds.push(
                json!({"id":id,"component":name,"label":format!("{name} / {id}"),
                "range":range,"insert":document.source.range(owner.close,owner.close),
                "library":kit,"prefabs":assets,"scene":scene,"placements":instances}),
            );
        }
        json!({"version":version,"worlds":worlds})
    }
}
