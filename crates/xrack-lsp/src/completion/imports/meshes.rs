//! Mesh query arguments and node selector completions.

use super::Workspace;
use super::metadata::{matches_asset_extension, obj_metadata, scene_metadata};
use super::rows::{enclosing_block, literal_field_value, scene_row_asset};
use crate::analysis::Source;
use crate::editor_tokens::Token;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use xrack_parser::builtins::OBJ_EXTENSION;

pub(in crate::completion) fn mesh_asset_query_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: Option<&Workspace<'_>>,
) -> Option<Vec<Value>> {
    let (query, method, asset_comma, argument, literal) = tokens
        .windows(4)
        .enumerate()
        .rev()
        .find_map(|(index, window)| {
            let [namespace, dot, method, open] = window else {
                return None;
            };
            if namespace.text != "Scene3D"
                || dot.text != "."
                || !matches!(
                    method.text,
                    "mesh-node"
                        | "material-map"
                        | "with-material-map"
                        | "without-material-map"
                        | "mesh-node-indices"
                        | "mesh-material-slots"
                        | "mesh-material"
                        | "mesh-animation-duration"
                        | "mesh-animation-node"
                        | "mesh-texture"
                )
                || open.text != "("
                || open.range.end > cursor
            {
                return None;
            }
            let mut depth = 0usize;
            let max_argument = match method.text {
                "mesh-material" => 2,
                "mesh-animation-node" => 3,
                _ => 1,
            };
            let mut asset_comma = None;
            let mut argument = 0;
            for (offset, token) in tokens[index + 4..].iter().enumerate() {
                if token.range.start >= cursor {
                    return None;
                }
                if !token.code() {
                    continue;
                }
                match token.text {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" if depth == 0 => return None,
                    ")" | "]" | "}" => depth -= 1,
                    "," if depth == 0 => {
                        let comma = index + 4 + offset;
                        let first = *asset_comma.get_or_insert(comma);
                        argument += 1;
                        let literal = tokens.get(comma + 1)?;
                        if literal.text.starts_with('"') && literal.blocks_completion(cursor) {
                            return Some((index, method.text, first, argument, literal));
                        }
                        if argument == max_argument {
                            return None;
                        }
                    }
                    _ => {}
                }
            }
            None
        })?;
    if matches!(
        method,
        "material-map" | "with-material-map" | "without-material-map"
    ) {
        return Some(asset_selector_items(
            source,
            literal,
            cursor,
            xrack_parser::builtins::SCENE_MATERIAL_MAP_FIELDS
                .iter()
                .map(|role| (*role).to_owned())
                .collect(),
            "3D material texture role",
        ));
    }
    if method == "mesh-node-indices" {
        let prefix = &literal.text[1..cursor - literal.range.start];
        let range = source.range(
            literal.range.start + 1,
            literal.range.end - usize::from(literal.quoted()),
        );
        return Some(
            ["all", "mesh", "camera", "light"]
                .into_iter()
                .filter(|kind| kind.starts_with(prefix))
                .map(|kind| {
                    json!({
                        "label": kind, "kind": 12, "detail": "glTF node category",
                        "textEdit": {"range": range, "newText": kind},
                    })
                })
                .collect(),
        );
    }
    let arguments: Vec<_> = tokens[query + 4..asset_comma]
        .iter()
        .filter(|token| token.code() || token.quoted())
        .collect();
    let workspace = workspace?;
    let path = scene_mesh_expression_path(tokens, query, &arguments)?;
    match method {
        "mesh-material-slots" => {
            gltf_selector_items(source, literal, cursor, &path, workspace, true)
        }
        "mesh-material" if argument == 2 => {
            gltf_selector_items(source, literal, cursor, &path, workspace, true)
        }
        "mesh-material" => {
            let selectors = if matches_asset_extension(Path::new(&path), &[OBJ_EXTENSION]) {
                obj_metadata(&path, workspace)?
                    .slots()
                    .flat_map(|(selector, name)| {
                        [
                            Some(selector.into_owned()),
                            name.map(|name| {
                                if name.starts_with('#') || name.starts_with("name:") {
                                    format!("name:{name}")
                                } else {
                                    name.to_owned()
                                }
                            }),
                        ]
                        .into_iter()
                        .flatten()
                    })
                    .collect()
            } else {
                let variant = match tokens.get(asset_comma + 2..asset_comma + 4) {
                    Some([comma, variant]) if comma.text == "," => {
                        serde_json::from_str::<String>(variant.text).unwrap_or_default()
                    }
                    _ => String::new(),
                };
                scene_metadata(&path, workspace)?
                    .material_slot_selectors(&variant)
                    .ok()?
            };
            Some(asset_selector_items(
                source,
                literal,
                cursor,
                selectors,
                "Source material slot",
            ))
        }
        "mesh-animation-duration" | "mesh-animation-node" if argument == 1 => {
            gltf_selector_items(source, literal, cursor, &path, workspace, false)
        }
        "mesh-animation-node" if argument == 2 => None,
        "mesh-texture" => {
            let metadata = scene_metadata(&path, workspace)?;
            let mut selectors = metadata.texture_selectors();
            if literal.text.starts_with("\"#") {
                selectors = (0..selectors.len())
                    .map(|index| format!("#{index}"))
                    .collect();
            }
            Some(asset_selector_items(
                source,
                literal,
                cursor,
                selectors,
                "glTF texture",
            ))
        }
        _ => mesh_node_selector_items(
            source,
            literal,
            cursor,
            &path,
            workspace,
            MeshNodeFilter::All,
        ),
    }
}

pub(super) fn scene_mesh_expression_path(
    tokens: &[Token<'_>],
    context: usize,
    arguments: &[&Token<'_>],
) -> Option<String> {
    Some(match arguments {
        [url, open, path, .., close]
            if url.text == "@mesh-url" && open.text == "(" && close.text == ")" =>
        {
            serde_json::from_str(path.text).ok()?
        }
        [loader, dot, field] if dot.text == "." => {
            let mut root = enclosing_block(tokens, context)?;
            while let Some(parent) = enclosing_block(tokens, root) {
                root = parent;
            }
            let members = &tokens[root + 1..];
            let end = members
                .iter()
                .scan(0usize, |depth, token| {
                    let state = *depth;
                    if token.code() {
                        match token.text {
                            "{" => *depth += 1,
                            "}" if *depth == 0 => return None,
                            "}" => *depth -= 1,
                            _ => {}
                        }
                    }
                    Some(state)
                })
                .collect::<Vec<_>>();
            if loader.text == "root" {
                members.windows(5).enumerate().find_map(|(index, window)| {
                    let [name, colon, url, open, path] = window else {
                        return None;
                    };
                    (end.get(index) == Some(&0)
                        && name.text == field.text
                        && matches!(colon.text, ":" | "<-")
                        && url.text == "@mesh-url"
                        && open.text == "("
                        && path.quoted())
                    .then(|| serde_json::from_str(path.text).ok())
                    .flatten()
                })?
            } else if field.text == "asset" {
                let open = members.windows(4).enumerate().find_map(|(index, window)| {
                    let [name, declare, kind, open] = window else {
                        return None;
                    };
                    (end.get(index) == Some(&0)
                        && name.text == loader.text
                        && declare.text == ":="
                        && kind.text == "MeshLoader3D"
                        && open.text == "{")
                        .then_some(index + 3)
                })?;
                members[open + 1..]
                    .windows(3)
                    .enumerate()
                    .find_map(|(relative, window)| {
                        let [property, colon, path] = window else {
                            return None;
                        };
                        let index = open + relative + 1;
                        (end.get(index) == Some(&1)
                            && enclosing_block(members, index) == Some(open)
                            && property.text == "source"
                            && matches!(colon.text, ":" | "<-")
                            && path.quoted())
                        .then(|| serde_json::from_str(path.text).ok())
                        .flatten()
                    })?
            } else {
                return None;
            }
        }
        _ => return None,
    })
}

#[derive(Clone, Copy)]
pub(super) enum MeshNodeFilter<'a> {
    ChildOf(&'a str),
    Unmapped(&'a std::collections::BTreeSet<String>),
    All,
    Root,
    Camera,
    Light,
}

pub(super) fn mesh_node_selector_items(
    source: &Source<'_>,
    literal: &Token<'_>,
    cursor: usize,
    path: &str,
    workspace: &Workspace<'_>,
    filter: MeshNodeFilter<'_>,
) -> Option<Vec<Value>> {
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let metadata = scene_metadata(path, workspace)?;
    let nodes = metadata.scene_node_addresses().ok()?;
    let parent = if let MeshNodeFilter::ChildOf(selector) = filter {
        let mut candidates = nodes.iter().enumerate().filter(|(_, node)| {
            if let Some(index) = selector.strip_prefix('#') {
                index.parse::<usize>().ok() == Some(node.source)
            } else if selector.starts_with('/') {
                node.path == selector
            } else {
                node.name == selector
            }
        });
        let first = candidates.next().map(|(index, _)| index);
        if first.is_none() || candidates.next().is_some() {
            return Some(Vec::new());
        }
        first
    } else {
        None
    };
    let mut labels: BTreeMap<String, Option<(&str, bool)>> = BTreeMap::new();
    for node in nodes {
        let accepted = match filter {
            MeshNodeFilter::All => true,
            // Names, full paths and numeric selectors can address the same joint.
            MeshNodeFilter::Unmapped(taken) => {
                !taken.contains(&node.path)
                    && !taken.contains(&format!("#{}", node.source))
                    && (node.name.is_empty()
                        || node.name.starts_with(['#', '/'])
                        || !taken.contains(node.name))
            }
            MeshNodeFilter::Root => node.parent.is_none(),
            MeshNodeFilter::ChildOf(_) => node.parent == parent,
            MeshNodeFilter::Camera => node.has_camera,
            MeshNodeFilter::Light => node.has_light,
        };
        let detail = match filter {
            MeshNodeFilter::Unmapped(_) => "glTF joint for animation retargeting",
            MeshNodeFilter::Root => "glTF root motion node",
            MeshNodeFilter::ChildOf(_) => "glTF child joint",
            MeshNodeFilter::Camera => "glTF camera node",
            MeshNodeFilter::Light => "glTF light node",
            MeshNodeFilter::All => match (node.has_mesh, node.has_camera, node.has_light) {
                (true, _, _) => "glTF mesh node",
                (_, true, _) => "glTF camera node",
                (_, _, true) => "glTF light node",
                _ => "glTF transform node",
            },
        };
        let name = if node.name.starts_with(['#', '/']) {
            ""
        } else {
            node.name
        };
        for label in [name.to_owned(), node.path, format!("#{}", node.source)] {
            if !label.is_empty() && label.starts_with(prefix) {
                labels
                    .entry(label)
                    .and_modify(|detail| *detail = None)
                    .or_insert(Some((detail, accepted)));
            }
        }
    }
    Some(
        labels
            .into_iter()
            .filter_map(|(label, detail)| {
                let (detail, accepted) = detail?;
                if !accepted {
                    return None;
                }
                let replacement = json!(label).to_string();
                Some(json!({
                    "label": label, "kind": 12, "detail": detail,
                    "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]},
                }))
            })
            .take(256)
            .collect(),
    )
}

pub(super) fn gltf_selector_items(
    source: &Source<'_>,
    literal: &Token<'_>,
    cursor: usize,
    path: &str,
    workspace: &Workspace<'_>,
    variants: bool,
) -> Option<Vec<Value>> {
    let metadata = scene_metadata(path, workspace)?;
    let (selectors, detail) = if variants {
        (
            metadata.material_variant_selectors(),
            "glTF material variant",
        )
    } else {
        (metadata.animation_selectors(), "glTF animation clip")
    };
    Some(asset_selector_items(
        source, literal, cursor, selectors, detail,
    ))
}

pub(super) fn asset_selector_items(
    source: &Source<'_>,
    literal: &Token<'_>,
    cursor: usize,
    selectors: Vec<String>,
    detail: &str,
) -> Vec<Value> {
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    selectors
        .into_iter()
        .filter(|label| label.starts_with(prefix))
        .map(|label| {
            let replacement = json!(label).to_string();
            json!({
                "label": label, "kind": 12, "detail": detail,
                "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]},
            })
        })
        .collect()
}

pub(super) fn scene_row_asset_with_bindings(tokens: &[Token<'_>], row: usize) -> Option<String> {
    let referenced_asset = |field| {
        let start = literal_field_value(tokens, row, field)?;
        let [owner, dot, member, end] = tokens.get(start..start + 4)? else {
            return None;
        };
        if dot.text != "." || !matches!(end.text, "," | "}" | ";") {
            return None;
        }
        scene_mesh_expression_path(tokens, row, &[owner, dot, member])
    };
    referenced_asset("mesh-asset")
        .or_else(|| scene_row_asset(tokens, row))
        .or_else(|| referenced_asset("mesh"))
}
