//! Shared token context for spatial references, named records and shader inputs.

use super::rows::{
    delimited_expression_end, enclosing_array, enclosing_block, scene_array_rows, scene_row_field,
    scene_row_string,
};
use crate::analysis::Source;
use crate::editor_tokens::{Token, name};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct SceneRowReference<'a> {
    pub(super) literal: &'a Token<'a>,
    pub(super) targets: BTreeMap<String, Option<&'a Token<'a>>>,
}

impl SceneRowReference<'_> {
    pub(super) fn values(self, source: &Source<'_>, cursor: usize, detail: &str) -> Vec<Value> {
        let Self { literal, targets } = self;
        let prefix = &literal.text[1..cursor - literal.range.start];
        let range = source.range(
            literal.range.start + 1,
            literal.range.end - usize::from(literal.quoted()),
        );
        targets
            .into_iter()
            .filter(|(name, target)| target.is_some() && name.starts_with(prefix))
            .map(|(name, _)| {
                let escaped = json!(name).to_string();
                json!({
                    "label": name, "kind": 12, "detail": detail,
                    "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}
                })
            })
            .collect()
    }

    pub(super) fn definition(self, source: &Source<'_>, uri: &str) -> Option<Value> {
        let name = serde_json::from_str::<String>(self.literal.text).ok()?;
        let target = self.targets.get(&name).copied().flatten()?;
        let quote = usize::from(target.quoted());
        Some(json!({
            "uri": uri,
            "range": source.range(target.range.start + quote, target.range.end - quote)
        }))
    }
}

pub(super) fn scene_node_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
    fields: &[&str],
    include_source: bool,
    nested_list: Option<&str>,
) -> Option<SceneRowReference<'a>> {
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (fields.contains(&field.text)
            && colon.text == ":"
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let mut row = enclosing_block(tokens, field)?;
    if let Some(name) = nested_list {
        let list = enclosing_array(tokens, row)?;
        let [field, colon] = tokens.get(list.checked_sub(2)?..list)? else {
            return None;
        };
        if field.text != name || colon.text != ":" {
            return None;
        }
        row = enclosing_block(tokens, list)?;
    }
    let list = enclosing_array(tokens, row)?;
    let mut targets = scene_row_targets(tokens, scene_array_rows(tokens, list));
    if !include_source && let Some(id) = scene_row_string(tokens, row, "id") {
        targets.remove(&id);
    }
    Some(SceneRowReference { literal, targets })
}

pub(super) fn scene_row_targets<'a>(
    tokens: &'a [Token<'a>],
    rows: impl IntoIterator<Item = usize>,
) -> BTreeMap<String, Option<&'a Token<'a>>> {
    let mut targets = BTreeMap::new();
    for candidate in rows {
        if scene_row_string(tokens, candidate, "lod-of").is_some_and(|name| !name.is_empty()) {
            continue;
        }
        let Some(id) = scene_row_field(tokens, candidate, "id") else {
            continue;
        };
        let Ok(name) = serde_json::from_str::<String>(id.text) else {
            continue;
        };
        if !name.is_empty() {
            targets
                .entry(name)
                .and_modify(|target| *target = None)
                .or_insert(Some(id));
        }
    }
    targets
}

pub(super) fn spatial_reference_literal<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
    property: &str,
) -> Option<(usize, &'a Token<'a>)> {
    tokens
        .array_windows()
        .enumerate()
        .find_map(|(index, [field, colon, literal])| {
            (field.text == property
                && matches!(colon.text, ":" | "<-")
                && literal.text.starts_with('"')
                && literal.blocks_completion(cursor))
            .then_some((index, literal))
        })
}

pub(super) fn enclosing_spatial_view(tokens: &[Token<'_>], mut scope: usize) -> Option<usize> {
    loop {
        scope = enclosing_block(tokens, scope)?;
        if tokens.get(scope.checked_sub(1)?)?.text == "SceneView3D" {
            return Some(scope);
        }
    }
}

pub(super) fn spatial_node_targets<'a>(
    tokens: &'a [Token<'a>],
    view: usize,
    origin: usize,
    exclude_descendants: bool,
) -> BTreeMap<String, Option<&'a Token<'a>>> {
    use xrack_parser::builtins::ItemKind;
    let mut ambiguous = BTreeSet::new();
    let mut targets = BTreeMap::new();
    let mut pending = vec![(view, String::new())];
    while let Some((parent, path)) = pending.pop() {
        let mut at = parent + 1;
        while let Some(token) = tokens.get(at) {
            if token.text == "}" {
                break;
            }
            if let Some([id, separator, kind, open]) = tokens.get(at..at + 4)
                && name(id.text)
                && separator.text == ":="
                && open.text == "{"
                && ItemKind::from_name(kind.text).is_some_and(|kind| {
                    kind.is_spatial()
                        && !matches!(kind, ItemKind::CollisionShape3D | ItemKind::PhysicsJoint3D)
                })
            {
                let key = if path.is_empty() {
                    id.text.to_owned()
                } else {
                    format!("{path}/{}", id.text)
                };
                targets
                    .entry(key.clone())
                    .and_modify(|target| {
                        *target = None;
                        ambiguous.insert(key.clone());
                    })
                    .or_insert((at + 3 != origin).then_some(id));
                if !exclude_descendants || at + 3 != origin {
                    pending.push((at + 3, key));
                }
                at += 3;
            }
            if matches!(tokens[at].text, "{" | "[" | "(") {
                let Some(end) = delimited_expression_end(tokens, at) else {
                    break;
                };
                at = end;
            } else {
                at += 1;
            }
        }
    }
    targets.retain(|path, _| {
        path.match_indices('/')
            .all(|(end, _)| !ambiguous.contains(&path[..end]))
    });
    targets
}

pub(super) fn spatial_declaration<'a>(
    tokens: &[Token<'a>],
    id: &Token<'_>,
) -> Option<(usize, &'a str)> {
    let start = tokens.partition_point(|token| token.range.start < id.range.start);
    Some((start + 3, tokens.get(start + 2)?.text))
}

pub(super) fn in_named_record_list(tokens: &[Token<'_>], position: usize, name: &str) -> bool {
    enclosing_block(tokens, position)
        .and_then(|row| enclosing_array(tokens, row))
        .and_then(|list| tokens.get(list.checked_sub(2)?..list))
        .is_some_and(|prefix| prefix[0].text == name && matches!(prefix[1].text, ":" | "<-"))
}

pub(super) fn scene_item_texture_literal<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(usize, &'a Token<'a>, &'a Token<'a>)> {
    tokens
        .windows(3)
        .enumerate()
        .find_map(|(index, window)| {
            let [field, colon, literal] = window else {
                return None;
            };
            ((matches!(
                field.text,
                "base-item"
                    | "specular-reflection-item"
                    | "scene-color-capture"
                    | "scene-depth-capture"
                    | "color-source"
                    | "depth-source"
                    | "stencil-source"
            ) || field.text == "texture-input"
                || field.text == "source"
                    && enclosing_block(tokens, index)
                        .and_then(|block| tokens.get(block.checked_sub(3)?..block))
                        .is_some_and(|prefix| {
                            matches!(prefix[0].text, "base-item" | "specular-reflection-item")
                                && matches!(prefix[1].text, ":" | "<-")
                        })
                || (field.text == "item"
                    || field.text == "capture"
                        && literal.text.strip_prefix('"').is_some_and(|text| {
                            text.starts_with(xrack_parser::builtins::CAPTURE_TEXTURE_PREFIX)
                        }))
                    && in_shader_texture_inputs(tokens, index))
                && matches!(colon.text, ":" | "<-")
                && literal.text.starts_with('"')
                && literal.blocks_completion(cursor))
            .then_some((index, field, literal))
        })
        .or_else(|| {
            let (literal_index, literal) = tokens.iter().enumerate().find(|(_, token)| {
                token.text.starts_with('"') && token.blocks_completion(cursor)
            })?;
            let list = enclosing_array(tokens, literal_index)?;
            let field_index = list.checked_sub(2)?;
            let [field, operator] = tokens.get(field_index..list)? else {
                return None;
            };
            (field.text == "texture-inputs" && matches!(operator.text, ":" | "<-")).then_some((
                field_index,
                field,
                literal,
            ))
        })
}

pub(super) fn in_shader_texture_inputs(tokens: &[Token<'_>], field: usize) -> bool {
    enclosing_block(tokens, field)
        .and_then(|row| enclosing_array(tokens, row))
        .and_then(|array| tokens.get(array.checked_sub(2)?..array))
        .is_some_and(|prefix| {
            matches!(
                prefix[0].text,
                "buffers" | "shader-textures" | "augment-textures"
            ) && matches!(prefix[1].text, ":" | "<-")
        })
}
