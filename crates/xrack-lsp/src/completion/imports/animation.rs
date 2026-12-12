//! Resolve clip names and animation sources.

use super::Workspace;
use super::meshes::{gltf_selector_items, scene_mesh_expression_path};
use super::rows::{enclosing_array, enclosing_block, literal_field_value};
use crate::analysis::Source;
use crate::completion::{Index, Role};
use crate::editor_tokens::Token;
use serde_json::Value;
use std::collections::BTreeSet;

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
pub(in crate::completion) fn blend_point_clip_values(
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
    let space = match point_type.name.as_str() {
        "AnimationBlendPoint2D" => "AnimationBlendSpace2D",
        "AnimationBlendPoint1D" => "AnimationBlendSpace1D",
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
        let Some(adapter) = imports.get(kind) else {
            continue;
        };
        let (binding, output) = match (space, adapter.name.as_str()) {
            ("AnimationBlendSpace2D", "AnimationBlendPose3D") => ("sample", "sample"),
            ("AnimationBlendSpace2D", "AnimationBlendSpaceMotion3D")
            | ("AnimationBlendSpace1D", "AnimationBlendRootMotion3D") => ("step", "last-step"),
            _ => continue,
        };
        if index.component(id) != Some(component) {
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

pub(in crate::completion) fn animation_player_clip_values(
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
