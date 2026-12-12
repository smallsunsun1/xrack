//! Effect buffers and texture input completion.

use super::captures::{
    augment_capture_context, capture_input_attachment, input_capture_reference,
    named_attachment_tokens, named_capture_row, scene_capture_values, shader_capture_view,
};
use super::context::scene_item_texture_literal;
use super::rows::{
    enclosing_array, enclosing_block, scene_row_field, scene_row_string, scene_view_rows,
};
use crate::analysis::Source;
use crate::completion::{Index, Role};
use crate::editor_tokens::Token;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(in crate::completion) fn scene_effect_buffer_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    if let Some((view, literal)) = input_capture_reference(tokens, cursor) {
        return scene_capture_values(source, tokens, view, literal, cursor, None);
    }
    let (field, kind, literal) = tokens.windows(3).enumerate().find_map(|(index, window)| {
        let [field, colon, literal] = window else {
            return None;
        };
        (matches!(
            field.text,
            "input"
                | "name"
                | "capture"
                | "scene-color-capture"
                | "scene-depth-capture"
                | "color-source"
                | "depth-source"
                | "stencil-source"
        ) && matches!(colon.text, ":" | "<-")
            && literal.text.starts_with('"')
            && literal.blocks_completion(cursor))
        .then_some((index, field.text, literal))
    })?;
    let row = enclosing_block(tokens, field)?;
    if matches!(kind, "scene-color-capture" | "scene-depth-capture") {
        return scene_capture_values(source, tokens, row, literal, cursor, None);
    }
    let previous_frame = kind == "name"
        && scene_row_field(tokens, row, "previous-frame").is_some_and(|value| value.text == "true");
    let binding_array = |list: usize, property| {
        list.checked_sub(2).is_some_and(|start| {
            tokens[start].text == property && matches!(tokens[start + 1].text, ":" | "<-")
        })
    };
    if matches!(kind, "color-source" | "depth-source" | "stencil-source") {
        let captures = enclosing_array(tokens, row)?;
        if !binding_array(captures, "scene-captures") {
            return None;
        }
        let view = enclosing_block(tokens, captures)?;
        return scene_capture_values(source, tokens, view, literal, cursor, Some(row));
    }
    if kind == "capture"
        && let Some(textures) = enclosing_array(tokens, row)
        && binding_array(textures, "shader-textures")
    {
        let view = shader_capture_view(tokens, textures)?;
        return scene_capture_values(source, tokens, view, literal, cursor, None);
    }
    if kind == "capture"
        && let Some(textures) = enclosing_array(tokens, row)
        && binding_array(textures, "augment-textures")
    {
        let (view, capture) = augment_capture_context(tokens, field)?;
        return scene_capture_values(source, tokens, view, literal, cursor, Some(capture));
    }
    let pass = if kind != "input" {
        let buffers = enclosing_array(tokens, row)?;
        if !binding_array(buffers, "buffers") {
            return None;
        }
        enclosing_block(tokens, buffers)?
    } else {
        row
    };
    let list = enclosing_array(tokens, pass)?;
    let (view, own_capture) = if binding_array(list, "scene-effects") {
        (enclosing_block(tokens, list)?, None)
    } else if binding_array(list, "effects") {
        let capture = enclosing_block(tokens, list)?;
        let captures = enclosing_array(tokens, capture)?;
        if !binding_array(captures, "scene-captures") {
            return None;
        }
        (enclosing_block(tokens, captures)?, Some(capture))
    } else {
        return None;
    };
    if kind == "capture" {
        let reads_color =
            scene_row_string(tokens, row, "attachment").is_none_or(|name| name == "color");
        return scene_capture_values(
            source,
            tokens,
            view,
            literal,
            cursor,
            own_capture.filter(|_| reads_color),
        );
    }
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let mut depth = 0;
    let mut names = BTreeSet::new();
    let end = if previous_frame { tokens.len() } else { pass };
    for (offset, token) in tokens[list + 1..end]
        .iter()
        .enumerate()
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" => {
                let output = list + 1 + offset;
                if depth == 0
                    && (!previous_frame
                        || scene_row_field(tokens, output, "history")
                            .is_some_and(|value| value.text == "true"))
                    && let Some(name) = scene_row_string(tokens, output, "output")
                    && !name.is_empty()
                    && name.starts_with(prefix)
                {
                    names.insert(name);
                }
                depth += 1;
            }
            "[" | "(" => depth += 1,
            "]" | "}" | ")" if depth == 0 => break,
            "]" | "}" | ")" => depth -= 1,
            _ => {}
        }
    }
    Some(
        names
            .into_iter()
            .map(|name| {
                let escaped = json!(name).to_string();
                let detail = if previous_frame {
                    "Previous frame scene effect buffer"
                } else {
                    "Earlier scene effect buffer"
                };
                json!({"label": name, "kind": 12, "detail": detail,
            "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
            })
            .collect(),
    )
}

pub(in crate::completion) fn scene_item_texture_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    text_len: usize,
) -> Option<Vec<Value>> {
    let (field_index, field, literal) = scene_item_texture_literal(tokens, cursor)?;
    let attachment = capture_input_attachment(field.text);
    let consumer = if attachment.is_some() {
        let row = enclosing_block(tokens, field_index)?;
        let view = if matches!(
            field.text,
            "color-source" | "depth-source" | "stencil-source"
        ) {
            let array = enclosing_array(tokens, row)?;
            let [property, operator] = tokens.get(array.checked_sub(2)?..array)? else {
                return None;
            };
            if property.text != "scene-captures" || !matches!(operator.text, ":" | "<-") {
                return None;
            }
            enclosing_block(tokens, array)?
        } else {
            row
        };
        if tokens.get(view.checked_sub(1)?)?.text != "SceneView3D" {
            return None;
        }
        Some(view)
    } else {
        None
    };
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, text_len);
    let role = &index.scopes[index.scope_at(cursor)].role;
    if field.text == "texture-input"
        && !matches!(
            role,
            Role::Element {
                kind: "Image" | "CustomRender",
                ..
            }
        )
        || field.text == "texture-inputs"
            && !matches!(
                role,
                Role::Element {
                    kind: "CustomRender",
                    ..
                }
            )
    {
        return None;
    }
    let component = index.component(index.scope_at(cursor))?;
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let capture_prefix = xrack_parser::builtins::CAPTURE_TEXTURE_PREFIX;
    if let Some(path) = prefix.strip_prefix(capture_prefix) {
        let mut choices = BTreeMap::<String, &str>::new();
        for (field_index, window) in tokens.windows(3).enumerate() {
            let [field, colon, value] = window else {
                continue;
            };
            if field.text != "texture-source"
                || !matches!(colon.text, ":" | "<-")
                || !value.quoted()
            {
                continue;
            }
            let scope = index.scope_at(field.range.start);
            if index.component(scope) != Some(component)
                || !matches!(
                    index.scopes[scope].role,
                    Role::Element {
                        kind: "SceneView3D",
                        ..
                    }
                )
            {
                continue;
            }
            let (Ok(producer), Some(view)) = (
                serde_json::from_str::<String>(value.text),
                enclosing_block(tokens, field_index),
            ) else {
                continue;
            };
            if producer.is_empty() || consumer == Some(view) {
                continue;
            }
            let producer_path = format!("{producer}/");
            let Some(capture_path) = path.strip_prefix(&producer_path) else {
                if producer_path.starts_with(path) {
                    choices.insert(
                        format!("{capture_prefix}{producer_path}"),
                        "Capture producer viewport",
                    );
                }
                continue;
            };
            for row in scene_view_rows(tokens, view, "scene-captures").unwrap_or_default() {
                if scene_row_field(tokens, row, "enabled")
                    .is_some_and(|value| value.text == "false")
                {
                    continue;
                }
                let Some(capture) = scene_row_string(tokens, row, "name")
                    .filter(|name| !name.is_empty() && !name.contains('/'))
                else {
                    continue;
                };
                let pass_path = format!("{capture}/");
                if let Some(partial) = capture_path.strip_prefix(&pass_path) {
                    let stencil = (attachment == Some("stencil"))
                        .then_some(("stencil", "Hardware stencil mask"));
                    for (candidate, detail) in xrack_parser::builtins::SCENE_CAPTURE_ATTACHMENTS
                        .iter()
                        .copied()
                        .chain(stencil)
                    {
                        if candidate.starts_with(partial)
                            && attachment.is_none_or(|kind| kind == candidate)
                        {
                            choices.insert(
                                format!("{capture_prefix}{producer_path}{pass_path}{candidate}"),
                                detail,
                            );
                        }
                    }
                    for output in named_attachment_tokens(tokens, row, attachment)
                        .filter_map(|output| serde_json::from_str::<String>(output.text).ok())
                        .filter(|output| output.starts_with(partial))
                    {
                        choices.insert(
                            format!("{capture_prefix}{producer_path}{pass_path}{output}"),
                            "Published named attachment",
                        );
                    }
                } else if pass_path.starts_with(capture_path) {
                    choices.insert(
                        format!("{capture_prefix}{producer_path}{pass_path}"),
                        "Named scene capture",
                    );
                }
            }
        }
        return Some(
            choices
                .into_iter()
                .map(|(name, detail)| {
                    let escaped = json!(name).to_string();
                    json!({"label": name, "kind": 12, "detail": detail,
                "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
                })
                .collect(),
        );
    }
    if let Some(kind) = attachment {
        if let Some((capture, partial)) = prefix.rsplit_once('/') {
            let row = named_capture_row(tokens, consumer?, capture)?;
            return Some(
                named_attachment_tokens(tokens, row, Some(kind))
                    .filter_map(|output| serde_json::from_str::<String>(output.text).ok())
                    .filter(|output| output.starts_with(partial))
                    .map(|output| {
                        let name = format!("{capture}/{output}");
                        let escaped = json!(name).to_string();
                        json!({"label": name, "kind": 12, "detail": "Named attachment",
                        "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
                    })
                    .collect(),
            );
        }
        let mut items = scene_effect_buffer_values(source, tokens, cursor).unwrap_or_default();
        if !prefix.is_empty() && capture_prefix.starts_with(prefix) {
            items.push(json!({"label": capture_prefix, "kind": 12, "detail": format!("Published capture {kind}"),
                "documentation": format!("Use capture:<viewport texture-source>/<capture name>/{kind}."),
                "textEdit": {"range": range, "newText": capture_prefix}}));
        }
        return Some(items);
    }
    let names: BTreeSet<_> = tokens
        .windows(3)
        .filter_map(|window| {
            let [field, colon, value] = window else {
                return None;
            };
            if !matches!(colon.text, ":" | "<-") || !value.quoted() {
                return None;
            }
            let scope = index.scope_at(field.range.start);
            if index.component(scope) != Some(component)
                || !matches!(
                    (field.text, &index.scopes[scope].role),
                    (
                        "texture-source",
                        Role::Element {
                            kind: "Rectangle" | "SceneView3D",
                            ..
                        }
                    ) | ("output-texture", Role::Element { kind: "Canvas", .. })
                )
            {
                return None;
            }
            serde_json::from_str::<String>(value.text)
                .ok()
                .filter(|name| !name.is_empty() && name.starts_with(prefix))
        })
        .collect();
    let mut items: Vec<_> = names
        .into_iter()
        .map(|name| {
            let escaped = json!(name).to_string();
            json!({"label": name, "kind": 12, "detail": "Live item texture source",
            "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
        })
        .collect();
    let native = xrack_parser::builtins::NATIVE_TEXTURE_PREFIX;
    if !prefix.is_empty() && prefix != native && native.starts_with(prefix) {
        items.push(json!({
            "label": native,
            "kind": 12,
            "detail": "Host GPU texture source",
            "documentation": "Append the name passed to Rust register_scene_texture. The current host supplies the texture when it is used.",
            "textEdit": {"range": range, "newText": native},
        }));
    }
    if !prefix.is_empty() && capture_prefix.starts_with(prefix) {
        items.push(
            json!({"label": capture_prefix, "kind": 12, "detail": "Scene capture output",
            "documentation": "Use capture:<viewport texture-source>/<capture name>/<attachment>.",
            "textEdit": {"range": range, "newText": capture_prefix}}),
        );
    }
    Some(items)
}
