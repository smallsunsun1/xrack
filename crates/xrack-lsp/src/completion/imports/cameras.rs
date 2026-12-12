//! Camera and level-of-detail declarations.

use super::Workspace;
use super::context::{
    SceneRowReference, enclosing_spatial_view, spatial_declaration, spatial_node_targets,
    spatial_reference_literal,
};
use super::meshes::scene_row_asset_with_bindings;
use super::metadata::scene_metadata;
use super::rows::{
    enclosing_array, enclosing_block, literal_field_value, scene_array_rows, scene_row_asset,
    scene_row_field, scene_row_string, scene_view_rows,
};
use crate::analysis::Source;
use crate::editor_tokens::Token;
use serde_json::{Value, json};
use std::collections::BTreeSet;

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

pub(in crate::completion) fn lod_model_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(spatial_lod_reference(tokens, cursor, "lod-of")?.values(source, cursor, "Primary Model3D"))
}

pub(in crate::completion) fn lod_model_definition(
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

pub(in crate::completion) fn lod_camera_definition(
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

pub(in crate::completion) fn scene_camera_values(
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
