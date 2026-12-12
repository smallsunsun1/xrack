//! Asset URLs, extensions, path suggestions and selectors.

use super::Workspace;
use super::meshes::{
    MeshNodeFilter, gltf_selector_items, mesh_node_selector_items, scene_row_asset_with_bindings,
};
use super::metadata::matches_asset_extension;
use super::rows::{enclosing_array, enclosing_block, inline_scene_list};
use crate::analysis::Source;
use crate::editor_tokens::{Token, name};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use xrack_parser::builtins::MESH_SOURCE_EXTENSIONS;

pub(super) fn scene_asset_extensions(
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

pub(in crate::completion) fn scene_asset_selector_values(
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

pub(in crate::completion) fn scene_asset_paths(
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
