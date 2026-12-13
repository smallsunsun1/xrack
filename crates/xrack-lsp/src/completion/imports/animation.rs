//! Resolve clip names and animation sources.

use super::Workspace;
use super::context::SceneRowReference;
use super::meshes::{
    MeshNodeFilter, gltf_selector_items, mesh_node_selector_items, scene_mesh_expression_path,
};
use super::rows::{
    enclosing_array, enclosing_block, literal_field_value, literal_scene_rows, scene_row_field,
};
use crate::analysis::Source;
use crate::completion::{Index, Role};
use crate::editor_tokens::Token;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn animation_source_path(tokens: &[Token<'_>], row: usize) -> Option<String> {
    animation_mesh_path(tokens, row, "source", "asset")
}

pub(super) fn animation_mesh_path(
    tokens: &[Token<'_>],
    row: usize,
    url: &str,
    asset: &str,
) -> Option<String> {
    let binding = |name| {
        let value = literal_field_value(tokens, row, name)?;
        let end = tokens[value..].iter().position(|token| token.text == ";")?;
        Some(tokens[value..value + end].iter().collect::<Vec<_>>())
    };
    match binding(url).as_deref() {
        None => scene_mesh_expression_path(tokens, row, &binding(asset)?),
        Some([empty]) if empty.text == r#""""# => {
            scene_mesh_expression_path(tokens, row, &binding(asset)?)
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

// Resolve a literal against its own skeleton, including imported aliases.
// Dynamic bone models are not enumerable at edit time.
fn bone_reference<'a>(
    text: &str,
    tokens: &'a [Token<'a>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<SceneRowReference<'a>> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let literal = tokens.get(end.checked_sub(1)?)?;
    if !literal.text.starts_with('"') || !literal.blocks_completion(cursor) {
        return None;
    }
    let [name, op, _] = tokens.get(end.checked_sub(3)?..end)? else {
        return None;
    };
    let row = if name.text == "root-bone" && matches!(op.text, ":" | "<-") {
        enclosing_block(tokens, end - 3)?
    } else if matches!(name.text, "joint" | "index-of") && op.text == "(" {
        let [receiver, dot] = tokens.get(end.checked_sub(5)?..end - 3)? else {
            return None;
        };
        if dot.text != "." {
            return None;
        }
        let code = tokens
            .iter()
            .filter(|token| token.code())
            .collect::<Vec<_>>();
        let index = Index::new(&code, text.len());
        let owner = &index.scopes[index.named_element(index.scope_at(cursor), receiver.text)?];
        tokens
            .binary_search_by_key(&owner.body, |token| token.range.end)
            .ok()?
    } else {
        return None;
    };
    let kind = tokens.get(row.checked_sub(1)?)?.text;
    if workspace.import_targets(tokens).get(kind)?.name != "Skeleton2D" {
        return None;
    }
    let mut targets = BTreeMap::new();
    for bone in literal_scene_rows(tokens, row, "bones") {
        let Some(token) = scene_row_field(tokens, bone, "name") else {
            continue;
        };
        if let Ok(label) = serde_json::from_str::<String>(token.text)
            && !label.is_empty()
        {
            targets
                .entry(label)
                .and_modify(|item| *item = None)
                .or_insert(Some(token));
        }
    }
    Some(SceneRowReference { literal, targets })
}

// Resolve either a direct Skeleton2D.animated binding or a component
// exposing the same property from its own inline skeleton.
fn animated_skeleton<'a>(
    tokens: &'a [Token<'a>],
    owner: usize,
    property: &str,
    text_len: usize,
) -> Option<(usize, &'a str)> {
    let at = literal_field_value(tokens, owner, property)?;
    let [receiver, dot, field, end] = tokens.get(at..at + 4)? else {
        return None;
    };
    if dot.text != "." || field.text != "animated" || end.text != ";" {
        return None;
    }
    let code = tokens
        .iter()
        .filter(|token| token.code())
        .collect::<Vec<_>>();
    let index = Index::new(&code, text_len);
    let scope = index.named_element(index.scope_at(receiver.range.start), receiver.text)?;
    let body = index.scopes[scope].body;
    let row = tokens
        .binary_search_by_key(&body, |token| token.range.end)
        .ok()?;
    Some((row, tokens.get(row.checked_sub(1)?)?.text))
}

fn joint_locations(
    text: &str,
    tokens: &[Token<'_>],
    row: usize,
    workspace: &Workspace<'_>,
    parent: Option<&str>,
) -> Option<BTreeMap<String, Value>> {
    let source = Source::new(text);
    let uri = workspace.uri(&workspace.entry)?;
    let rows = literal_scene_rows(tokens, row, "bones");
    let mut names = BTreeMap::new();
    for (i, &key) in rows.iter().enumerate() {
        let Some(name) =
            super::rows::scene_row_string(tokens, key, "name").filter(|name| !name.is_empty())
        else {
            continue;
        };
        names
            .entry(name)
            .and_modify(|v| *v = None)
            .or_insert(Some(i));
    }
    let mut result = BTreeMap::new();
    let owner = match parent {
        Some(name) if !name.is_empty() => {
            let Some(&Some(index)) = names.get(name) else {
                return Some(result);
            };
            Some(index)
        }
        _ => None,
    };
    for (name, index) in names {
        let Some(row) = index.and_then(|i| rows.get(i)).copied() else {
            continue;
        };
        if let Some(expected) = owner {
            let actual =
                scene_row_field(tokens, row, "parent").and_then(|t| t.text.parse::<usize>().ok());
            if actual != Some(expected) {
                continue;
            }
        }
        let token = scene_row_field(tokens, row, "name")?;
        let range = source.range(token.range.start + 1, token.range.end - 1);
        result.insert(name, serde_json::json!({"uri":uri,"range":range}));
    }
    Some(result)
}

fn foot_bones(
    text: &str,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<(usize, BTreeMap<String, Value>)> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let [field, op, value] = tokens.get(end.checked_sub(3)?..end)? else {
        return None;
    };
    if !matches!(field.text, "upper-bone" | "lower-bone" | "foot-bone")
        || !matches!(op.text, ":" | "<-")
        || !value.text.starts_with('"')
        || !value.blocks_completion(cursor)
    {
        return None;
    }
    let owner = enclosing_block(tokens, end - 3)?;
    let imports = workspace.import_targets(tokens);
    if imports.get(tokens.get(owner.checked_sub(1)?)?.text)?.name != "FootIK2D" {
        return None;
    }
    let parent = match field.text {
        "lower-bone" => super::rows::scene_row_string(tokens, owner, "upper-bone"),
        "foot-bone" => super::rows::scene_row_string(tokens, owner, "lower-bone"),
        _ => None,
    };
    let (rig, kind) = animated_skeleton(tokens, owner, "animated", text.len())?;
    let target = imports.get(kind)?;
    if target.name == "Skeleton2D" {
        return Some((
            end - 1,
            joint_locations(text, tokens, rig, workspace, parent.as_deref())?,
        ));
    }
    let remote = workspace.for_entry(&target.file);
    let content = workspace.load(&target.file)?;
    let fields = crate::editor_tokens::scan(&content);
    let code = fields
        .iter()
        .filter(|token| token.code())
        .collect::<Vec<_>>();
    let index = Index::new(&code, content.len());
    let item = index
        .scopes
        .iter()
        .find(|scope| matches!(scope.role,Role::Component{name,..} if name==target.name))?;
    let row = fields
        .binary_search_by_key(&item.body, |t| t.range.end)
        .ok()?;
    let (rig, kind) = animated_skeleton(&fields, row, "animated", content.len())?;
    if remote.import_targets(&fields).get(kind)?.name != "Skeleton2D" {
        return None;
    }
    Some((
        end - 1,
        joint_locations(&content, &fields, rig, &remote, parent.as_deref())?,
    ))
}

pub(in crate::completion) fn bone_definition(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
    uri: &str,
) -> Option<Value> {
    if let Some((at, mut targets)) = foot_bones(text, tokens, cursor, workspace) {
        let name = serde_json::from_str::<String>(tokens[at].text).ok()?;
        return targets.remove(&name);
    }
    bone_reference(text, tokens, cursor, workspace)?.definition(source, uri)
}

pub(in crate::completion) fn animation_player_clip_values(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    if let Some((at, targets)) = foot_bones(text, tokens, cursor, workspace) {
        return Some(super::meshes::asset_selector_items(
            source,
            &tokens[at],
            cursor,
            targets.into_keys().collect(),
            "2D leg joint",
        ));
    }
    if let Some(reference) = bone_reference(text, tokens, cursor, workspace) {
        return Some(reference.values(source, cursor, "2D skeleton bone"));
    }
    if let Some([field, op, value]) = tokens.get(end.checked_sub(3)?..end)
        && matches!(op.text, ":" | "<-")
        && value.text.starts_with('"')
        && value.blocks_completion(cursor)
    {
        let row = enclosing_block(tokens, end - 3)?;
        let kind = tokens.get(row.checked_sub(1)?)?.text;
        let imports = workspace.import_targets(tokens);
        let component = imports.get(kind)?.name.as_str();
        if component == "JointMap3D" && matches!(field.text, "source-node" | "target-node") {
            let array = enclosing_array(tokens, row)?;
            let owner = enclosing_block(tokens, array)?;
            let controller = imports.get(tokens.get(owner.checked_sub(1)?)?.text)?;
            if controller.name != "AnimationRetarget3D"
                || controller.file != imports.get(kind)?.file
                || literal_field_value(tokens, owner, "mapping")? != array
            {
                return None;
            }
            let (url, asset) = if field.text == "source-node" {
                ("source", "source-asset")
            } else {
                ("target", "target-asset")
            };
            let path = animation_mesh_path(tokens, owner, url, asset)?;
            let taken = literal_scene_rows(tokens, owner, "mapping")
                .into_iter()
                .filter(|other| *other != row)
                .filter_map(|other| super::rows::scene_row_string(tokens, other, field.text))
                .collect::<BTreeSet<_>>();
            return mesh_node_selector_items(
                source,
                value,
                cursor,
                &path,
                workspace,
                MeshNodeFilter::Unmapped(&taken),
            );
        }
        if (component, field.text) == ("AnimationRetarget3D", "clip-name") {
            let path = animation_mesh_path(tokens, row, "source", "source-asset")?;
            return gltf_selector_items(source, value, cursor, &path, workspace, false);
        }
        let parent = match (component, field.text) {
            ("FootIK3D", "lower-node") => super::rows::scene_row_string(tokens, row, "upper-node"),
            ("FootIK3D", "foot-node") => super::rows::scene_row_string(tokens, row, "lower-node"),
            _ => None,
        };
        let node_filter = match (component, field.text) {
            ("FootIK3D", "upper-node" | "lower-node" | "foot-node") => Some(
                parent
                    .as_deref()
                    .filter(|name| !name.is_empty())
                    .map_or(MeshNodeFilter::All, MeshNodeFilter::ChildOf),
            ),
            (
                "CharacterAnimator3D"
                | "AnimationRootMotion3D"
                | "AnimationBlendRootMotion3D"
                | "AnimationBlendSpaceMotion3D",
                "node",
            ) => Some(MeshNodeFilter::Root),
            ("AnimationLayer3D", "root-node") => Some(MeshNodeFilter::All),
            (
                "CharacterAnimator3D",
                "idle" | "walk" | "run" | "rising" | "falling" | "landing" | "blocked" | "sliding"
                | "climbing",
            )
            | ("AnimationRootMotion3D" | "AnimationLayer3D", "clip-name") => None,
            _ => return None,
        };
        let path = animation_source_path(tokens, row)?;
        return if let Some(filter) = node_filter {
            mesh_node_selector_items(source, value, cursor, &path, workspace, filter)
        } else {
            gltf_selector_items(source, value, cursor, &path, workspace, false)
        };
    }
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
