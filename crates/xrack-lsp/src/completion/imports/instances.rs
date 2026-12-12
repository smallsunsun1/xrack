//! Spatial instance references and source locations.

use super::context::{
    SceneRowReference, enclosing_spatial_view, spatial_declaration, spatial_node_targets,
    spatial_reference_literal,
};
use super::rows::{
    enclosing_array, enclosing_block, literal_field_value, scene_row_field, scene_row_string,
};
use crate::analysis::Source;
use crate::editor_tokens::{Token, name};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn spatial_instance_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(SceneRowReference<'a>, bool)> {
    let (field, literal) = spatial_reference_literal(tokens, cursor, "instance-of")
        .or_else(|| spatial_reference_literal(tokens, cursor, "instance-root"))?;
    let origin = enclosing_block(tokens, field)?;
    if tokens.get(origin.checked_sub(1)?)?.text != "Model3D" {
        return None;
    }
    let view = enclosing_spatial_view(tokens, origin)?;
    let coordinate_root = tokens[field].text == "instance-root";
    let has_value = |row, property| {
        literal_field_value(tokens, row, property)
            .and_then(|value| tokens.get(value))
            .is_some_and(|value| value.text != r#""""#)
    };
    let follows_prototype = |row| has_value(row, "instance-of");
    let links = follows_prototype(origin);
    let exclude = if coordinate_root && !links {
        view
    } else {
        origin
    };
    let mut targets = spatial_node_targets(tokens, view, exclude, coordinate_root && links);
    targets.retain(|_, target| {
        let Some((row, kind)) = target.and_then(|id| spatial_declaration(tokens, id)) else {
            return false;
        };
        if has_value(row, "lod-of") {
            return false;
        }
        coordinate_root
            || kind == "Model3D"
                && !follows_prototype(row)
                && ["mesh", "mesh-asset", "geometry"]
                    .into_iter()
                    .any(|name| has_value(row, name))
    });
    Some((SceneRowReference { literal, targets }, coordinate_root))
}

pub(in crate::completion) fn spatial_instance_reference_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    spatial_instance_reference(tokens, cursor)?
        .0
        .definition(source, uri)
}

pub(in crate::completion) fn scene_instance_reference_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    if let Some((reference, coordinate_root)) = spatial_instance_reference(tokens, cursor) {
        let detail = if coordinate_root {
            "Scene instance coordinate root"
        } else {
            "Scene model prototype"
        };
        return Some(reference.values(source, cursor, detail));
    }
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (matches!(field.text, "instance-of" | "instance-root")
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let root = tokens[field].text == "instance-root";
    let row = enclosing_block(tokens, field)?;
    let record = tokens.get(row.checked_sub(1)?)?.text;
    if !name(record) {
        return None;
    }
    let list = enclosing_array(tokens, row)?;
    let mut depth = 0usize;
    let mut candidates = BTreeMap::new();
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(list + 1)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" => {
                if depth == 0
                    && tokens
                        .get(index - 1)
                        .is_some_and(|token| token.text == record)
                    && let Some(label) = scene_row_string(tokens, index, "id")
                    && !label.is_empty()
                {
                    let links = scene_row_field(tokens, index, "instance-of")
                        .is_some_and(|target| target.text != r#""""#);
                    let alternative = scene_row_field(tokens, index, "lod-of")
                        .is_some_and(|target| target.text != r#""""#);
                    let eligible = !alternative
                        && if root {
                            index != row || !links
                        } else {
                            index != row
                                && !links
                                && scene_row_field(tokens, index, "mesh")
                                    .is_some_and(|mesh| mesh.text != r#""""#)
                        };
                    candidates
                        .entry(label)
                        .and_modify(|valid| *valid = false)
                        .or_insert(eligible);
                }
                depth += 1;
            }
            "[" | "(" => depth += 1,
            "]" | "}" | ")" if depth == 0 => break,
            "]" | "}" | ")" => depth -= 1,
            _ => {}
        }
    }
    let detail = if root {
        "Scene instance coordinate root"
    } else {
        "Scene model prototype"
    };
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    Some(
        candidates
            .into_iter()
            .filter(|(label, valid)| *valid && label.starts_with(prefix))
            .map(|(label, _)| {
                let replacement = json!(label).to_string();
                json!({
                    "label": label, "kind": 12, "detail": detail,
                    "textEdit": {"range": range, "newText": &replacement[1..replacement.len() - 1]},
                })
            })
            .collect(),
    )
}
