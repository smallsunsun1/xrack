//! Read authored scene rows and fields from incomplete editor tokens.

use crate::analysis::Source;
use crate::editor_tokens::{Token, name};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(super) fn enclosing_block(tokens: &[Token<'_>], before: usize) -> Option<usize> {
    let mut nested = 0usize;
    (0..before).rev().find(|&index| {
        let token = &tokens[index];
        if token.code() {
            match token.text {
                "}" => nested += 1,
                "{" if nested == 0 => return true,
                "{" => nested -= 1,
                _ => {}
            }
        }
        false
    })
}

pub(super) enum RowMesh {
    Asset(String),
    Primitive(String),
}

pub(super) fn scene_row_asset(tokens: &[Token<'_>], open: usize) -> Option<String> {
    match scene_row_mesh(tokens, open)? {
        RowMesh::Asset(path) => Some(path),
        RowMesh::Primitive(_) => None,
    }
}

pub(super) fn scene_row_mesh(tokens: &[Token<'_>], open: usize) -> Option<RowMesh> {
    let mut depth = 0usize;
    for (offset, token) in tokens[open + 1..].iter().enumerate() {
        if !token.code() {
            continue;
        }
        match token.text {
            "{" => depth += 1,
            "}" if depth == 0 => break,
            "}" => depth -= 1,
            "mesh" if depth == 0 => {
                let start = open + offset + 1;
                let Some([_, colon, value]) = tokens.get(start..start + 3) else {
                    continue;
                };
                if !matches!(colon.text, ":" | "<-") {
                    continue;
                }
                if value.quoted() {
                    let key: String = serde_json::from_str(value.text).ok()?;
                    if xrack_parser::builtins::scene_primitive_slots(&key).is_some() {
                        return Some(RowMesh::Primitive(key));
                    }
                    continue;
                }
                let Some([paren, path, end]) = tokens.get(start + 3..start + 6) else {
                    continue;
                };
                if value.text == "@mesh-url"
                    && paren.text == "("
                    && matches!(end.text, ")" | ",")
                    && path.quoted()
                {
                    return serde_json::from_str::<String>(path.text)
                        .ok()
                        .map(RowMesh::Asset);
                }
            }
            _ => {}
        }
    }
    None
}

pub(super) fn enclosing_array(tokens: &[Token<'_>], before: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens[..before]
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "]" | "}" | ")" => depth += 1,
            "[" if depth == 0 => return Some(index),
            "{" | "(" if depth == 0 => return None,
            "[" | "{" | "(" => depth -= 1,
            _ => {}
        }
    }
    None
}

pub(super) fn scene_row_string(tokens: &[Token<'_>], open: usize, name: &str) -> Option<String> {
    let value = scene_row_field(tokens, open, name)?;
    serde_json::from_str(value.text).ok()
}

pub(super) fn scene_row_field<'a>(
    tokens: &'a [Token<'_>],
    open: usize,
    name: &str,
) -> Option<&'a Token<'a>> {
    let mut depth = 0usize;
    for (offset, token) in tokens[open + 1..]
        .iter()
        .enumerate()
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" if depth == 0 => break,
            "}" | "]" | ")" => depth -= 1,
            field if depth == 0 && field == name => {
                let start = open + offset + 2;
                let [colon, value] = tokens.get(start..start + 2)? else {
                    return None;
                };
                if matches!(colon.text, ":" | "<-") {
                    return Some(value);
                }
            }
            _ => {}
        }
    }
    None
}

pub(super) fn literal_field_value(tokens: &[Token<'_>], open: usize, name: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open + 1) {
        if !token.code() {
            continue;
        }
        match token.text {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" if depth == 0 => return None,
            "}" | "]" | ")" => depth -= 1,
            field
                if depth == 0
                    && field == name
                    && matches!(tokens.get(index + 1)?.text, ":" | "<-") =>
            {
                return Some(index + 2);
            }
            _ => {}
        }
    }
    None
}

pub(super) fn literal_scene_rows(tokens: &[Token<'_>], view: usize, property: &str) -> Vec<usize> {
    let Some(array) = literal_field_value(tokens, view, property)
        .filter(|&array| tokens.get(array).is_some_and(|token| token.text == "["))
    else {
        return Vec::new();
    };
    scene_array_rows(tokens, array)
}

pub(super) fn scene_array_rows(tokens: &[Token<'_>], array: usize) -> Vec<usize> {
    let mut rows = Vec::new();
    let mut depth = 0usize;
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(array + 1)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" if depth == 0 => {
                rows.push(index);
                depth += 1;
            }
            "{" | "[" | "(" => depth += 1,
            "]" | "}" | ")" if depth == 0 => break,
            "]" | "}" | ")" => depth -= 1,
            _ => {}
        }
    }
    rows
}

/// Follow static scene properties through prepared and combined scene expressions.
pub(super) fn scene_view_rows(
    tokens: &[Token<'_>],
    view: usize,
    property: &str,
) -> Option<Vec<usize>> {
    scene_rows(tokens, view, property, false)
}

pub(super) fn scene_rows(
    tokens: &[Token<'_>],
    view: usize,
    property: &str,
    complete: bool,
) -> Option<Vec<usize>> {
    let mut pending = vec![literal_field_value(tokens, view, property)?];
    let mut visited = BTreeSet::new();
    let mut rows = None::<Vec<usize>>;
    while let Some(expression) = pending.pop() {
        if !visited.insert(expression) {
            if complete {
                return None;
            }
            continue;
        }
        if complete {
            let end = scene_expression_end(tokens, expression)?;
            if !matches!(tokens.get(end)?.text, "," | ")" | ";" | "}") {
                return None;
            }
        }
        if !complete
            && matches!(property, "color-attachments" | "subpasses")
            && let Some((left, right)) = scene_conditional_arms(tokens, expression)
        {
            pending.extend([right, left]);
            continue;
        }
        match tokens.get(expression).map(|token| token.text) {
            Some("[") => rows
                .get_or_insert_with(Vec::new)
                .extend(scene_array_rows(tokens, expression)),
            Some("root") => {
                let Some([dot, member]) = tokens.get(expression + 1..expression + 3) else {
                    continue;
                };
                if dot.text != "." || !name(member.text) {
                    continue;
                }
                if let Some(next) = component_scene_field(tokens, view, member.text) {
                    pending.push(next);
                } else if complete {
                    return None;
                }
            }
            Some("Scene3D") if property == "model" => {
                let Some([dot, function, open]) = tokens.get(expression + 1..expression + 4) else {
                    continue;
                };
                if dot.text == "." && open.text == "(" {
                    let argument = expression + 4;
                    match function.text {
                        "prepare" => pending.push(argument),
                        "combine" => {
                            if let Some(next) = second_scene_argument(tokens, argument) {
                                pending.push(next);
                            } else if complete {
                                return None;
                            }
                            pending.push(argument);
                        }
                        _ => {}
                    }
                }
            }
            _ if complete => return None,
            _ => {}
        }
    }
    rows
}

pub(super) fn scene_conditional_arms(tokens: &[Token<'_>], start: usize) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut nested = 0usize;
    let mut first = None;
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(start)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "[" | "(" | "{" => depth += 1,
            "]" | ")" | "}" if depth == 0 => break,
            "]" | ")" | "}" => depth -= 1,
            "," | ";" if depth == 0 => break,
            "?" if depth == 0 => {
                if first.is_none() {
                    first = Some(index + 1);
                } else {
                    nested += 1;
                }
            }
            ":" if depth == 0 && first.is_some() => {
                if nested == 0 {
                    return Some((first?, index + 1));
                }
                nested -= 1;
            }
            _ => {}
        }
    }
    None
}

fn scene_expression_end(tokens: &[Token<'_>], start: usize) -> Option<usize> {
    if tokens.get(start)?.text == "root" && tokens.get(start + 1)?.text == "." {
        return Some(start + 3);
    }
    let open = if tokens[start].text == "[" {
        start
    } else {
        let [scene, dot, function, paren] = tokens.get(start..start + 4)? else {
            return None;
        };
        if scene.text != "Scene3D"
            || dot.text != "."
            || paren.text != "("
            || !matches!(function.text, "prepare" | "combine")
        {
            return None;
        }
        start + 3
    };
    delimited_expression_end(tokens, open)
}

pub(super) fn delimited_expression_end(tokens: &[Token<'_>], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token.text {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
}

pub(super) fn component_scene_field(
    tokens: &[Token<'_>],
    view: usize,
    member: &str,
) -> Option<usize> {
    literal_field_value(tokens, scene_component(tokens, view)?.0, member)
}

pub(super) fn scene_component<'a>(tokens: &[Token<'a>], view: usize) -> Option<(usize, &'a str)> {
    let mut container = view;
    loop {
        container = enclosing_block(tokens, container)?;
        let component = tokens[..container]
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, token)| token.code())
            .take_while(|(_, token)| !matches!(token.text, "{" | "}" | ";"))
            .find(|(_, token)| token.text == "component");
        if let Some((index, _)) = component {
            return Some((container, tokens.get(index + 1)?.text));
        }
    }
}

pub(super) fn scene_object_mesh(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    view: usize,
    row: usize,
) -> Option<Value> {
    let mut current = row;
    let mut visited = BTreeSet::new();
    let mut mesh = None;
    let mut insertion = None;
    loop {
        if !visited.insert(current) {
            return None;
        }
        if ["geometry", "mesh-asset"]
            .iter()
            .any(|name| literal_field_value(tokens, current, name).is_some())
        {
            return None;
        }
        if mesh.is_none() {
            mesh = literal_field_value(tokens, current, "mesh").map(|value| (value, insertion));
        }
        let end = delimited_expression_end(tokens, current)?;
        let mut index = current + 1;
        let mut base = None;
        while index < end - 1 {
            match tokens[index].text {
                "{" | "[" | "(" => index = delimited_expression_end(tokens, index)?,
                ".." => {
                    base = Some(index);
                    break;
                }
                _ => index += 1,
            }
        }
        let Some(base) = base else { break };
        let [root, dot, member] = tokens.get(base + 1..base + 4)? else {
            return None;
        };
        if root.text != "root"
            || dot.text != "."
            || !matches!(tokens.get(base + 4)?.text, "," | "}")
        {
            return None;
        }
        insertion.get_or_insert(tokens[base].range.start);
        let value = component_scene_field(tokens, view, member.text)?;
        current = value + 1;
        if !name(tokens[value].text) || tokens.get(current)?.text != "{" {
            return None;
        }
        let end = delimited_expression_end(tokens, current)?;
        if !matches!(tokens.get(end)?.text, ";" | "}") {
            return None;
        }
    }
    let (value, insertion) = mesh?;
    let token = tokens.get(value)?;
    let from_file = token.text == "@mesh-url";
    let (reference, end) = if from_file {
        if tokens.get(value + 1)?.text != "(" {
            return None;
        }
        (
            tokens.get(value + 2)?,
            delimited_expression_end(tokens, value + 1)?,
        )
    } else {
        (token, value + 1)
    };
    if !reference.quoted() || !matches!(tokens.get(end)?.text, "," | ";" | "}") {
        return None;
    }
    let path: String = serde_json::from_str(reference.text).ok()?;
    let (start, stop, prefix, suffix) = if let Some(offset) = insertion {
        let suffix = if from_file {
            &text[reference.range.end..tokens[end - 1].range.end]
        } else {
            ")"
        };
        (offset, offset, "mesh: @mesh-url(", format!("{suffix}, "))
    } else if from_file {
        (
            reference.range.start,
            reference.range.end,
            "",
            String::new(),
        )
    } else {
        (
            reference.range.start,
            reference.range.end,
            "@mesh-url(",
            ")".to_owned(),
        )
    };
    Some(json!({
        "path": path,
        "fromFile": from_file,
        "range": source.range(start, stop),
        "literal": &text[start..stop],
        "prefix": prefix,
        "suffix": suffix,
    }))
}

fn second_scene_argument(tokens: &[Token<'_>], first: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(first)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" if depth == 0 => return None,
            "}" | "]" | ")" => depth -= 1,
            "," if depth == 0 => return Some(index + 1),
            _ => {}
        }
    }
    None
}

pub(super) fn inline_scene_list<'a>(tokens: &[Token<'a>], row: usize) -> Option<(&'a str, usize)> {
    let array = enclosing_array(tokens, row)?;
    let [property, colon] = tokens.get(array.checked_sub(2)?..array)? else {
        return None;
    };
    let view = enclosing_block(tokens, array)?;
    (matches!(colon.text, ":" | "<-") && tokens.get(view.checked_sub(1)?)?.text == "SceneView3D")
        .then_some((property.text, view))
}

pub(super) fn inline_particle_list<'a>(
    tokens: &[Token<'a>],
    row: usize,
) -> Option<(&'a str, usize)> {
    inline_scene_list(tokens, row).filter(|(property, _)| {
        matches!(
            *property,
            "particle-emitters" | "particle-affectors" | "particle-instance-models"
        )
    })
}
