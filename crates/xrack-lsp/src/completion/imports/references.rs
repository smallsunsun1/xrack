//! Scene hierarchy, particle references and model attachments.

use super::Workspace;
use super::context::{
    SceneRowReference, enclosing_spatial_view, in_named_record_list, scene_node_reference,
    scene_row_targets, spatial_declaration, spatial_node_targets, spatial_reference_literal,
};
use super::meshes::{MeshNodeFilter, mesh_node_selector_items, scene_row_asset_with_bindings};
use super::rows::{
    delimited_expression_end, enclosing_array, enclosing_block, inline_particle_list,
    inline_scene_list, scene_array_rows, scene_row_field, scene_row_string, scene_view_rows,
};
use crate::analysis::Source;
use crate::editor_tokens::Token;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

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

pub(in crate::completion) fn scene_attachment_values(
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

pub(in crate::completion) fn scene_particle_group_values(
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

pub(in crate::completion) fn scene_attachment_definition(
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

pub(in crate::completion) fn scene_particle_emitter_values(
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

pub(in crate::completion) fn scene_particle_emitter_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    scene_particle_emitter_scope(tokens, cursor)?.definition(source, uri)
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

pub(in crate::completion) fn capture_model_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(capture_model_reference(tokens, cursor)?.values(source, cursor, "Scene capture model"))
}

pub(in crate::completion) fn capture_model_definition(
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

pub(in crate::completion) fn particle_scene_shape_values(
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

pub(in crate::completion) fn particle_scene_shape_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    particle_scene_shape_scope(tokens, cursor)?.definition(source, uri)
}

pub(in crate::completion) fn model_blend_node_values(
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

pub(in crate::completion) fn model_blend_node_definition(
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

pub(in crate::completion) fn look_at_node_values(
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

pub(in crate::completion) fn look_at_node_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    spatial_aim_reference(tokens, cursor)
        .or_else(|| scene_node_reference(tokens, cursor, &["look-at"], false, None))?
        .definition(source, uri)
}

pub(in crate::completion) fn scene_parent_node_values(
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
