//! Paths, reflections, decals, skin joints and light targets.

use super::context::{
    SceneRowReference, enclosing_spatial_view, scene_node_reference, scene_row_targets,
    spatial_node_targets, spatial_reference_literal,
};
use super::rows::{
    enclosing_array, enclosing_block, scene_component, scene_row_field, scene_row_string,
    scene_view_rows,
};
use super::sources::scene_source_view;
use crate::analysis::Source;
use crate::editor_tokens::{Token, name};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ops::Range;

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

pub(in crate::completion) fn path_target_values(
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

pub(in crate::completion) fn path_target_definition(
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

pub(in crate::completion) fn reflection_plane_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(reflection_plane_reference(tokens, cursor)?.values(source, cursor, "Planar reflection"))
}

pub(in crate::completion) fn reflection_plane_definition(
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

pub(in crate::completion) fn decal_target_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    Some(decal_target_reference(tokens, cursor)?.values(source, cursor, "Decal receiver"))
}

pub(in crate::completion) fn decal_target_definition(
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

pub(in crate::completion) fn skin_joint_values(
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

pub(in crate::completion) fn skin_joint_definition(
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

pub(in crate::completion) fn scene_light_scope_values(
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

pub(in crate::completion) fn scene_light_scope_definition(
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
