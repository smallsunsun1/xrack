//! Scene and prefab identities are scoped to a named GameWorld. A lookup of
//! "cell" resolves through the placement's actual prefab in the open library.
use super::{
    Target, Workspace,
    edit_records::{Context, Document, Name, body, coordinate, end_expression},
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
    parts: Vec<Part>,
    source: Option<Value>,
}
#[derive(Serialize)]
struct Part {
    #[serde(flatten)]
    id: Name,
    parent: Option<Value>,
    offset: Option<Value>,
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

fn part_offset(
    doc: &Document<'_>,
    row: usize,
    module: &Path,
    imports: &BTreeMap<String, Target>,
) -> Option<Value> {
    let start = literal_field_value(&doc.tokens, row, "offset")?;
    let pose = &doc.tokens[start..end_expression(&doc.tokens, start)?];
    let [ty, left, .., right] = pose else {
        return None;
    };
    let t = imports.get(ty.text)?;
    if left.text != "{"
        || right.text != "}"
        || t.name != "GameSpawnPose"
        || t.file != module.with_file_name("spawn_pool.xr")
    {
        return None;
    }
    let q = literal_field_value(pose, 1, "orientation")?;
    let expr = &pose[q..end_expression(pose, q)?];
    let [class, dot, method, open, args @ .., close] = expr else {
        return None;
    };
    if class.text != "Quaternion3D" || dot.text != "." || open.text != "(" || close.text != ")" {
        return None;
    }
    let components = match method.text {
        "identity" if args.is_empty() => vec![0., 0., 0., 1.],
        "new" => args
            .split(|t| t.text == ",")
            .map(super::edit_records::number)
            .collect::<Option<Vec<_>>>()?,
        _ => return None,
    };
    if components.len() != 4 {
        return None;
    }
    Some(json!({
        "center":point(doc,pose,"center","Point2D")?,
        "position":point(doc,pose,"position","Point3D")?,
        "orientation": doc.field(expr,Some(json!(components)))?
    }))
}

// Completion only needs identities. Collect spans and pose literals once
// for an inspection request, keeping them off the per-keystroke path.
fn prefabs<const EDIT: bool>(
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
            let parent = if EDIT {
                field(doc, part, "parent").and_then(|v| {
                    let start = literal_field_value(&doc.tokens, part, "parent")?;
                    doc.field(&doc.tokens[start..start + 1], Some(json!(v.name)))
                })
            } else {
                None
            };
            parts.push(Part {
                id: field(doc, part, "id")?,
                parent,
                offset: if EDIT {
                    part_offset(doc, part, module, imports)
                } else {
                    None
                },
            });
        }
        let start = row - 1;
        let source = if EDIT {
            end_expression(&doc.tokens, start)
                .and_then(|end| doc.field(&doc.tokens[start..end], None))
        } else {
            None
        };
        result.push(Prefab {
            id: field(doc, row, "id")?,
            parts,
            source,
        });
    }
    Some(result)
}
fn physics_names(
    doc: &Document<'_>,
    open: usize,
    property: &str,
    module: &Path,
    imports: &BTreeMap<String, Target>,
    record: &str,
) -> Option<Vec<Name>> {
    let mut result = Vec::new();
    for row in literal_scene_rows(&doc.tokens, open, property) {
        let ty = imports.get(doc.tokens[row - 1].text)?;
        if ty.file != module || ty.name != record {
            return None;
        }
        result.push(field(doc, row, "id")?);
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
    let parts = |owner, instance: &str| {
        let (_, items) = ctx.list_source(owner, "GameWorld", "placements", placements)?;
        let item = items.iter().find(|item| item.id.name == instance)?;
        let (uri, assets) = ctx.list_source(owner, "GameWorld", "prefabs", prefabs::<false>)?;
        let kit = assets.into_iter().find(|kit| kit.id.name == item.prefab)?;
        Some((
            uri,
            kit.parts.into_iter().map(|p| p.id).collect(),
            "Prefab part",
        ))
    };
    let (owner, key) = match prefix.as_slice() {
        [.., field_name, colon] if colon.text == ":" && field_name.text == "parent" => {
            // IDs are stable when the parent is declared later. Exclude
            // descendants as well as the current row to prevent cycles.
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
            let rows = literal_scene_rows(&doc.tokens, open, "parts");
            let at = rows.iter().position(|&row| row == current)?;
            if at == 0 {
                return Some((
                    workspace.uri(&workspace.entry)?,
                    Vec::new(),
                    "Prefab parent",
                ));
            }
            let mut valid = std::collections::BTreeSet::new();
            let mut children = BTreeMap::<String, Vec<String>>::new();
            let mut names = Vec::new();
            for (i, row) in rows.into_iter().enumerate() {
                let Some(t) = imports.get(doc.tokens[row - 1].text) else {
                    continue;
                };
                if t.name != ty.name || t.file != ty.file || row == current {
                    continue;
                }
                let Some(id) = field(&doc, row, "id") else {
                    continue;
                };
                if i == 0 {
                    valid.insert(id.name.clone());
                } else if let Some(parent) = field(&doc, row, "parent") {
                    children
                        .entry(parent.name)
                        .or_default()
                        .push(id.name.clone());
                }
                names.push(id);
            }
            let mut pending = valid.iter().cloned().collect::<Vec<_>>();
            while let Some(current) = pending.pop() {
                for child in children.remove(&current).unwrap_or_default() {
                    if valid.insert(child.clone()) {
                        pending.push(child);
                    }
                }
            }
            names.retain(|n| valid.contains(&n.name));
            return Some((workspace.uri(&workspace.entry)?, names, "Prefab parent"));
        }
        [.., key, colon] if colon.text == ":" && matches!(key.text, "first" | "second") => {
            let value = &index.scopes[scope];
            let Role::RecordValue(class) = value.role else {
                return None;
            };
            let Role::Element { kind, .. } = index.scopes[value.parent].role else {
                return None;
            };
            let record = imports.get(class)?;
            if record.name != "WorldJoint" || record.file != imports.get(kind)?.file {
                return None;
            }
            let other = field(
                &doc,
                body(&doc, value.body)?,
                if key.text == "first" {
                    "second"
                } else {
                    "first"
                },
            );
            let (uri, mut names) = ctx.list_source(
                value.parent,
                "GameWorld",
                "rigid-bodies",
                |d, o, p, m, i| physics_names(d, o, p, m, i, "WorldRigidBody"),
            )?;
            if let Some(other) = other {
                names.retain(|n| n.name != other.name);
            }
            return Some((uri, names, "World rigid body"));
        }
        [.., key, colon] if colon.text == ":" && matches!(key.text, "id" | "part") => {
            let part = &index.scopes[scope];
            let Role::RecordValue(class) = part.role else {
                return None;
            };
            let Role::Element { kind, .. } = index.scopes[part.parent].role else {
                return None;
            };
            let ty = imports.get(class)?;
            if key.text == "id"
                && ty.name == "WorldJointMotor"
                && ty.file == imports.get(kind)?.file
            {
                let (uri, names) =
                    ctx.list_source(part.parent, "GameWorld", "joints", |d, o, p, m, i| {
                        physics_names(d, o, p, m, i, "WorldJoint")
                    })?;
                return Some((uri, names, "World joint"));
            }
            if !matches!(
                ty.name.as_str(),
                "WorldTransform" | "WorldCollider" | "WorldRigidBody"
            ) || ty.file != imports.get(kind)?.file
            {
                return None;
            }
            if key.text == "part" {
                if ty.name != "WorldCollider" {
                    return None;
                }
                let instance = field(&doc, body(&doc, part.body)?, "id")?;
                return parts(part.parent, &instance.name);
            }
            (part.parent, "entity")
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
                && matches!(method.text, "joint-of" | "joint-active" | "drive-joint") =>
        {
            let owner = index.named_element(scope, controller.text)?;
            let (property, record, label) = if method.text == "drive-joint" {
                ("motors", "WorldJointMotor", "World joint motor")
            } else {
                ("joints", "WorldJoint", "World joint")
            };
            let (uri, names) = ctx.list_source(owner, "GameWorld", property, |d, o, p, m, i| {
                physics_names(d, o, p, m, i, record)
            })?;
            return Some((uri, names, label));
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
            return parts(owner, &instance);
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
            let (uri, list) = ctx.list_source(owner, "GameWorld", "prefabs", prefabs::<false>)?;
            Some((
                uri,
                list.into_iter().map(|v| v.id).collect(),
                "World prefab",
            ))
        }
    }
}

// Edits address individual signed literals. The enclosing pose, separators,
// comments, import aliases and arbitrary orientation expression stay intact.
fn axes(doc: &Document<'_>, args: &[Token<'_>], pixels: bool) -> Option<Vec<Value>> {
    let fields = args
        .split(|t| t.text == ",")
        .map(|part| {
            let field = doc.field(part, Some(json!(coordinate(part, pixels)?)))?;
            (field["comment"] == false).then_some(field)
        })
        .collect::<Option<Vec<_>>>()?;
    (fields.len() == if pixels { 2 } else { 3 }).then_some(fields)
}

fn point(doc: &Document<'_>, pose: &[Token<'_>], key: &str, kind: &str) -> Option<Vec<Value>> {
    let start = literal_field_value(pose, 1, key)?;
    let end = end_expression(pose, start)?;
    vector_fields(doc, &pose[start..end], kind)
}

fn vector_fields(doc: &Document<'_>, expr: &[Token<'_>], kind: &str) -> Option<Vec<Value>> {
    let [ty, dot, new, open, args @ .., close] = expr else {
        return None;
    };
    if ty.text != kind
        || dot.text != "."
        || new.text != "new"
        || open.text != "("
        || close.text != ")"
    {
        return None;
    }
    axes(doc, args, matches!(kind, "Point2D" | "Vector2D"))
}

fn placement_table(ctx: &Context<'_, '_>, owner: usize, module: &Path) -> Option<Value> {
    let doc = ctx.document;
    let open = body(doc, ctx.index.scopes[owner].body)?;
    let (a, b) = doc.expression(open, "placements")?;
    let (open, key) = match &doc.tokens[a..b] {
        [first, ..] if first.text == "[" => (open, "placements"),
        [root, dot, name] if root.text == "root" && dot.text == "." => (
            body(doc, ctx.index.scopes[ctx.index.component(owner)?].body)?,
            name.text,
        ),
        _ => return None,
    };
    let kind = doc
        .tokens
        .get(literal_field_value(&doc.tokens, open, key)? + 1)?
        .text;
    let ty = ctx.imports.get(kind)?;
    if ty.file != module || ty.name != "WorldPlacement" {
        return None;
    }
    doc.table(
        open,
        key,
        kind,
        &["id", "prefab", "room", "lifetime", "pose"],
        |key, expr| match (key, expr) {
            ("id" | "prefab" | "room", [value]) if value.quoted() => {
                Some(json!(serde_json::from_str::<String>(value.text).ok()?))
            }
            ("lifetime", [ty, sep, value]) if sep.text == "::" => {
                let t = ctx.imports.get(ty.text)?;
                (t.file == module && t.name == "WorldLifetime").then(|| json!(value.text))
            }
            ("pose", [receiver, dot, method, left, args @ .., right])
                if dot.text == "."
                    && method.text == "pose"
                    && left.text == "("
                    && right.text == ")" =>
            {
                let index = ctx.index.named_element(owner, receiver.text)?;
                let Role::Element { kind, .. } = ctx.index.scopes[index].role else {
                    return None;
                };
                let space = ctx.imports.get(kind)?;
                if space.file != module || space.name != "GameWorldSpace" {
                    return None;
                }
                Some(json!({"space":receiver.text,"position":axes(doc, args, false)?}))
            }
            ("pose", [ty, left, .., right]) if left.text == "{" && right.text == "}" => {
                let t = ctx.imports.get(ty.text)?;
                if t.name != "GameSpawnPose" || t.file != module.with_file_name("spawn_pool.xr") {
                    return None;
                }
                let center = point(doc, expr, "center", "Point2D");
                let position = point(doc, expr, "position", "Point3D");
                (center.is_some() || position.is_some())
                    .then(|| json!({"center":center,"position":position}))
            }
            _ => None,
        },
    )
}

// Insert beside the exact named GameWorld import, even if several libraries
// use different local aliases. Do not shadow a declaration in this document.
fn world_record_import(
    ctx: &Context<'_, '_>,
    owner: usize,
    record: &str,
) -> Option<(String, Value)> {
    let Role::Element { kind, .. } = ctx.index.scopes[owner].role else {
        return None;
    };
    let doc = ctx.document;
    let tokens = doc.tokens.iter().collect::<Vec<_>>();
    let mut kind_name = record.to_owned();
    for n in 2.. {
        if !tokens.iter().any(|t| t.text == kind_name) {
            break;
        }
        kind_name = format!("{record}{n}");
    }
    for clause in super::named_imports(&tokens) {
        for binding in clause.names.split(|t| t.text == ",") {
            if let [first, ..] = binding
                && first.text == "GameWorld"
                && binding.last()?.text == kind
            {
                let pos = first.range.start;
                let spelling = if kind_name == record {
                    format!("{record}, ")
                } else {
                    format!("{record} as {kind_name}, ")
                };
                return Some((
                    kind_name,
                    json!({"range":doc.source.range(pos,pos),"expected":"","text":spelling}),
                ));
            }
        }
    }
    None
}

// The private preview adapter must refer to the world's exact record type
// even when a game already uses an alias or declares its own WorldEdit.
fn edit_type(ctx: &Context<'_, '_>, owner: usize, module: &Path) -> Option<Value> {
    if let Some((alias, _)) = ctx
        .imports
        .iter()
        .find(|(_, t)| t.name == "WorldEdit" && t.file == module)
    {
        return Some(json!({"kind":alias}));
    }
    let (kind, import) = world_record_import(ctx, owner, "WorldEdit")?;
    Some(json!({"kind":kind,"import":import}))
}

// A sparse list lets older worlds keep their original placement declarations.
// Never synthesize a second binding over an expression or an imported table.
fn sparse_table(ctx: &Context<'_, '_>, owner: usize, module: &Path, name: &str) -> Value {
    let colliders = name == "colliders";
    let (record, keys): (_, &[&str]) = match name {
        "colliders" => (
            "WorldCollider",
            &["id", "part", "sensor", "layer", "mask", "shapes"],
        ),
        "joints" => (
            "WorldJoint",
            &[
                "id",
                "kind",
                "first",
                "second",
                "first-anchor",
                "second-anchor",
                "first-rotation",
                "second-rotation",
                "min",
                "max",
            ],
        ),
        "motors" => (
            "WorldJointMotor",
            &["id", "target", "stiffness", "damping", "max-force"],
        ),
        "rigid-bodies" => (
            "WorldRigidBody",
            &[
                "id",
                "mode",
                "mass",
                "gravity-scale",
                "friction",
                "restitution",
                "lock-rotation",
                "velocity",
                "angular-velocity",
            ],
        ),
        _ => ("WorldTransform", &["id", "rotation", "scale"]),
    };
    let doc = ctx.document;
    let scope = &ctx.index.scopes[owner];
    let Some(open) = body(doc, scope.body) else {
        return Value::Null;
    };
    let named = |record: &str| {
        ctx.imports
            .iter()
            .find(|(_, t)| t.name == record && t.file == module)
            .map(|(s, _)| s.clone())
    };
    let mut import = Value::Null;
    let mut resolve = |record: &str| {
        if let Some(alias) = named(record) {
            return Some(alias);
        }
        let (local, edit) = world_record_import(ctx, owner, record)?;
        if import.is_null() {
            import = edit;
        } else {
            let text = format!("{}{}", import["text"].as_str()?, edit["text"].as_str()?);
            import["text"] = text.into();
        }
        Some(local)
    };
    let existing = literal_field_value(&doc.tokens, open, name);
    if existing.is_some() && named(record).is_none() {
        return Value::Null;
    }
    let Some(kind) = resolve(record) else {
        return json!({"missingImport":true});
    };
    let shape_types = if colliders {
        let (Some(shape), Some(variant)) = (resolve("WorldShape"), resolve("WorldShapeKind"))
        else {
            return json!({"missingImport":true});
        };
        Some((shape, variant))
    } else {
        None
    };
    let body_mode = if name == "rigid-bodies" {
        let Some(mode) = resolve("WorldBodyMode") else {
            return json!({"missingImport":true});
        };
        Some(mode)
    } else {
        None
    };
    let joint_kind = if name == "joints" {
        let Some(alias) = resolve("WorldJointKind") else {
            return json!({"missingImport":true});
        };
        Some(alias)
    } else {
        None
    };
    let mut table = if let Some(start) = existing {
        if doc.tokens.get(start).is_none_or(|v| v.text != "[") {
            return Value::Null;
        }
        let parse = |key: &str, expr: &[Token<'_>]| match (key, expr) {
            ("id" | "part" | "first" | "second", [token]) if token.quoted() => {
                Some(json!(serde_json::from_str::<String>(token.text).ok()?))
            }
            ("sensor" | "lock-rotation", [token]) => Some(json!(token.text.parse::<bool>().ok()?)),
            ("mode", [ty, sep, tag])
                if Some(ty.text) == body_mode.as_deref()
                    && sep.text == "::"
                    && matches!(tag.text, "Fixed" | "Planar" | "Spatial") =>
            {
                Some(json!(tag.text))
            }
            ("kind", [ty, sep, tag])
                if Some(ty.text) == joint_kind.as_deref()
                    && sep.text == "::"
                    && matches!(
                        tag.text,
                        "Prismatic" | "Revolute" | "Fixed" | "Distance" | "Spherical"
                    ) =>
            {
                Some(json!(tag.text))
            }
            ("first-anchor" | "second-anchor", _) => {
                Some(json!(vector_fields(doc, expr, "Point3D")?))
            }
            (
                "mass" | "gravity-scale" | "friction" | "restitution" | "min" | "max" | "target"
                | "stiffness" | "damping" | "max-force",
                _,
            ) => Some(json!(super::edit_records::number(expr)?)),
            ("mask" | "layer", [token]) => Some(json!(token.text.parse::<u32>().ok()?)),
            (
                "rotation" | "scale" | "velocity" | "angular-velocity" | "first-rotation"
                | "second-rotation",
                _,
            ) => Some(json!(vector_fields(doc, expr, "Vector3D")?)),
            ("shapes", _) => {
                let (shape, variant) = shape_types.as_ref()?;
                doc.inline_table(
                    expr,
                    shape,
                    &["kind", "map-offset", "map-size", "offset", "size"],
                    |field, tokens| match (field, tokens) {
                        ("kind", [ty, sep, tag])
                            if ty.text == variant
                                && sep.text == "::"
                                && matches!(tag.text, "Box" | "Sphere" | "Capsule") =>
                        {
                            Some(json!(tag.text))
                        }
                        ("map-offset" | "map-size", _) => {
                            Some(json!(vector_fields(doc, tokens, "Vector2D")?))
                        }
                        ("size" | "offset", _) => {
                            Some(json!(vector_fields(doc, tokens, "Vector3D")?))
                        }
                        _ => None,
                    },
                )
            }
            _ => None,
        };
        if let Some(list) = doc.table(open, name, &kind, keys, parse) {
            list
        } else if colliders {
            // Flat box records in early Pocket Port projects. Keep their
            // original expressions and only offer an explicit migration.
            let Some(mut flat) = doc.table(
                open,
                name,
                &kind,
                &[
                    "id",
                    "part",
                    "sensor",
                    "layer",
                    "mask",
                    "map-offset",
                    "map-size",
                    "offset",
                    "size",
                ],
                parse,
            ) else {
                return Value::Null;
            };
            flat["legacy"] = true.into();
            flat
        } else {
            return Value::Null;
        }
    } else {
        let insert = doc.source.range(scope.body, scope.body);
        json!({"kind":kind,"rows":[],"insert":insert})
    };
    if let Some((shape, variant)) = shape_types {
        table["shape"] = shape.into();
        table["variant"] = variant.into();
    }
    if let Some(mode) = body_mode.or(joint_kind) {
        table["variant"] = mode.into();
    }
    if !import.is_null() {
        table["import"] = import;
    }
    table
}

// Match direct repeaters to the named space they draw into. Selecting the
// first available viewport would silently mix two worlds in the same window.
fn world_views(ctx: &Context<'_, '_>, owner: usize, id: &str) -> Value {
    let mut maps = std::collections::BTreeSet::new();
    let mut scenes = std::collections::BTreeSet::new();
    for seq in ctx.document.tokens.windows(5) {
        if seq[0].text != "in"
            || seq[1].text != id
            || seq[2].text != "."
            || seq[3].text != "entities"
            || seq[4].text != ":"
        {
            continue;
        }
        let parent = ctx.index.scope_at(seq[0].range.start);
        if ctx.index.component(parent) != ctx.index.component(owner) {
            continue;
        }
        if let Role::Element {
            kind,
            id: Some(view),
        } = ctx.index.scopes[parent].role
        {
            if kind == "SceneView3D" {
                scenes.insert(view);
            } else {
                maps.insert(view);
            }
        }
    }
    let unique = |set: std::collections::BTreeSet<&str>| {
        if set.len() == 1 {
            json!(set.first())
        } else {
            Value::Null
        }
    };
    json!({"map": unique(maps), "scene": unique(scenes)})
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
            let Some(world) = imports.get(kind).filter(|v| v.name == "GameWorld") else {
                continue;
            };
            let Some(owner) = index.component(i).map(|i| &index.scopes[i]) else {
                continue;
            };
            let Role::Component { name, .. } = owner.role else {
                continue;
            };
            let (kit, assets) = ctx
                .list_source(i, "GameWorld", "prefabs", prefabs::<true>)
                .unwrap_or_default();
            let (scene, instances) = ctx
                .list_source(i, "GameWorld", "placements", placements)
                .unwrap_or_default();
            let range = document.source.range(
                code[scope.header.start].range.start,
                scope.close.min(text.len()),
            );
            let (_, room_names) = ctx
                .list_source(i, "GameWorld", "rooms", rooms)
                .unwrap_or_default();
            worlds.push(
                json!({"id":id,"component":name,"label":format!("{name} / {id}"),
                "views":world_views(&ctx, i, id), "rooms":room_names,
                "table":placement_table(&ctx, i, &world.file),
                "transforms":sparse_table(&ctx, i, &world.file, "transforms"),
                "colliders":sparse_table(&ctx, i, &world.file, "colliders"),
                "bodies":sparse_table(&ctx, i, &world.file, "rigid-bodies"),
                "joints":sparse_table(&ctx,i,&world.file,"joints"),
                "motors":sparse_table(&ctx,i,&world.file,"motors"),
                "edit":edit_type(&ctx, i, &world.file),
                "range":range,"insert":document.source.range(owner.close,owner.close),
                "library":kit,"prefabs":assets,"scene":scene,"placements":instances}),
            );
        }
        json!({"version":version,"worlds":worlds})
    }
}
