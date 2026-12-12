//! Authored geometry and imported mesh material slots.

use super::Workspace;
use super::metadata::{matches_asset_extension, obj_metadata, scene_metadata};
use super::rows::{RowMesh, enclosing_block, literal_field_value, scene_row_mesh};
use crate::analysis::Source;
use crate::editor_tokens::Token;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use xrack_parser::builtins::OBJ_EXTENSION;

fn geometry_mesh_slots(tokens: &[Token<'_>], row: usize) -> Option<BTreeMap<String, String>> {
    let value = literal_field_value(tokens, row, "geometry")?;
    let geometry = value + 1;
    if tokens.get(geometry)?.text != "{" {
        return None;
    }
    if literal_field_value(tokens, geometry, "vertices").is_none() {
        let shape = tokens.get(literal_field_value(tokens, geometry, "shape")?)?;
        if !matches!(shape.text, "\"text\"" | "\"path\"") {
            return None;
        }
        return Some(BTreeMap::from([
            ("front".into(), "Front face of the extruded outline".into()),
            ("back".into(), "Back face of the extruded outline".into()),
            ("side".into(), "Walls of the extruded outline".into()),
        ]));
    }
    let mut slots = BTreeMap::from([(
        "surface".into(),
        "Material for unassigned primitives".into(),
    )]);
    if let Some(subsets) = literal_field_value(tokens, geometry, "subsets")
        && tokens.get(subsets)?.text == "["
    {
        let mut depth = 0usize;
        for (index, token) in tokens.iter().enumerate().skip(subsets + 1) {
            if !token.code() {
                continue;
            }
            match token.text {
                "]" if depth == 0 => break,
                "{" if depth == 0 => {
                    depth += 1;
                    if let Some(name) = literal_field_value(tokens, index, "name")
                        .and_then(|at| tokens.get(at))
                        .filter(|name| name.quoted())
                        .and_then(|name| serde_json::from_str::<String>(name.text).ok())
                        .filter(|name| !name.is_empty())
                    {
                        let selector = if name.starts_with('#') || name.starts_with("name:") {
                            format!("name:{name}")
                        } else {
                            name
                        };
                        slots.insert(selector, "Authored mesh subset".into());
                    }
                }
                "{" | "[" | "(" => depth += 1,
                "}" | "]" | ")" => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    Some(slots)
}

pub(in crate::completion) fn scene_material_slot_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: Option<&Workspace<'_>>,
) -> Option<Vec<Value>> {
    let (field, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (field.text == "slot"
            && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, literal))
    })?;
    let style = enclosing_block(tokens, field)?;
    let palette = enclosing_block(tokens, style)?;
    let mut binding = tokens[..palette].iter().rev().filter(|token| token.code());
    binding.next()?;
    if !matches!(binding.next()?.text, ":" | "<-") || binding.next()?.text != "material-slots" {
        return None;
    }
    let row = enclosing_block(tokens, palette)?;
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let slots = if let Some(slots) = geometry_mesh_slots(tokens, row) {
        slots
    } else {
        let mut slots = BTreeMap::new();
        match scene_row_mesh(tokens, row)? {
            RowMesh::Primitive(key) => {
                for (index, &name) in xrack_parser::builtins::scene_primitive_slots(&key)?
                    .iter()
                    .enumerate()
                {
                    slots.insert(format!("#{index}"), "Built-in material slot".to_owned());
                    if !name.is_empty() {
                        slots.insert(name.to_owned(), format!("Built-in material #{index}"));
                    }
                }
            }
            RowMesh::Asset(asset)
                if matches_asset_extension(Path::new(&asset), &[OBJ_EXTENSION]) =>
            {
                for (selector, name) in obj_metadata(&asset, workspace?)?.slots() {
                    slots.insert(selector.into_owned(), "OBJ material slot".into());
                    if let Some(name) = name {
                        let selector = if name.starts_with('#') || name.starts_with("name:") {
                            format!("name:{name}")
                        } else {
                            name.to_owned()
                        };
                        slots.insert(selector, "OBJ material slot".into());
                    }
                }
            }
            RowMesh::Asset(asset) => {
                let metadata = scene_metadata(&asset, workspace?)?;
                for index in 0..metadata.material_count() {
                    let name = metadata.material_name(index);
                    let detail = name.map_or_else(
                        || "glTF material index".into(),
                        |name| format!("glTF material {name}"),
                    );
                    slots.insert(format!("#{index}"), detail);
                    if let Some(name) = name {
                        let selector = if name.starts_with('#') || name.starts_with("name:") {
                            format!("name:{name}")
                        } else {
                            name.to_owned()
                        };
                        slots
                            .entry(selector)
                            .or_insert_with(|| format!("glTF material #{index}"));
                    }
                }
                if metadata.uses_default_material() {
                    slots.insert("#default".into(), "glTF implicit material".into());
                }
            }
        }
        slots
    };
    Some(
        slots
            .into_iter()
            .filter(|(name, _)| name.starts_with(prefix))
            .map(|(name, detail)| {
                let escaped = json!(name).to_string();
                json!({"label": name, "kind": 12, "detail": detail,
            "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
            })
            .collect(),
    )
}
