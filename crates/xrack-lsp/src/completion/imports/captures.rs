//! Capture constants, named outputs and attachment references.

use super::context::{
    enclosing_spatial_view, in_named_record_list, in_shader_texture_inputs,
    scene_item_texture_literal,
};
use super::rows::{
    component_scene_field, delimited_expression_end, enclosing_array, enclosing_block,
    literal_field_value, literal_scene_rows, scene_conditional_arms, scene_row_field,
    scene_row_string, scene_view_rows,
};
use super::{Workspace, normalize};
use crate::analysis::Source;
use crate::completion::{Index, Role};
use crate::editor_tokens::{self, Token, name};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;

pub(super) fn shader_capture_view(tokens: &[Token<'_>], mut open: usize) -> Option<usize> {
    loop {
        open = enclosing_block(tokens, open)?;
        if tokens.get(open.checked_sub(1)?)?.text == "SceneView3D" {
            return Some(open);
        }
        let mut header = tokens[..open]
            .iter()
            .rev()
            .filter(|token| token.code())
            .take_while(|token| !matches!(token.text, "{" | "}" | ";"));
        if header.any(|token| token.text == "component") {
            break;
        }
    }
    // A component property can supply a material without an enclosing view.
    // Offer targets when the component has one unambiguous declaration site.
    let mut depth = 1;
    let mut view = None;
    for (index, token) in tokens
        .iter()
        .enumerate()
        .skip(open + 1)
        .filter(|(_, token)| token.code())
    {
        match token.text {
            "{" => {
                depth += 1;
                if tokens[index - 1].text == "SceneView3D"
                    && literal_field_value(tokens, index, "scene-captures").is_some()
                {
                    if view.is_some() {
                        return None;
                    }
                    view = Some(index);
                }
            }
            "}" => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    view
}

pub(super) fn capture_output_declarations<'a>(
    tokens: &'a [Token<'a>],
    field: usize,
) -> Option<Vec<&'a Token<'a>>> {
    if in_named_record_list(tokens, field, "target-blends") {
        let row = enclosing_block(tokens, field)?;
        let state = enclosing_block(tokens, enclosing_array(tokens, row)?)?;
        let mut names = BTreeSet::new();
        return Some(
            tokens
                .windows(2)
                .enumerate()
                .filter_map(|(i, pair)| {
                    (pair[0].text == "SceneView3D" && pair[1].text == "{").then_some(i + 1)
                })
                .flat_map(|view| {
                    scene_view_rows(tokens, view, "scene-captures")
                        .unwrap_or_default()
                        .into_iter()
                        .filter(move |&capture| {
                            capture_pipeline_record(tokens, view, capture) == Some(state)
                                || scene_view_rows(tokens, capture, "subpasses")
                                    .into_iter()
                                    .flatten()
                                    .any(|pass| {
                                        capture_pipeline_record(tokens, view, pass) == Some(state)
                                    })
                        })
                })
                .flat_map(|capture| named_output_tokens(tokens, capture))
                .filter(|name| names.insert(name.range.start))
                .collect(),
        );
    }
    if !in_shader_texture_inputs(tokens, field) {
        return None;
    }
    let input = enclosing_block(tokens, field)?;
    let capture = scene_row_string(tokens, input, "capture")?;
    if let Some((producer, capture, output)) = published_capture_path(&capture) {
        let row = published_capture_row(tokens, tokens[field].range.start, producer, capture)?;
        return Some(
            named_attachment_tokens(tokens, row, None)
                .filter(|name| {
                    serde_json::from_str::<String>(name.text).is_ok_and(|name| name == output)
                })
                .collect(),
        );
    }
    let view = shader_capture_view(tokens, input)?;
    let row = named_capture_row(tokens, view, &capture)?;
    Some(named_attachment_tokens(tokens, row, None).collect())
}

fn capture_constant_context<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(usize, &'a Token<'a>)> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let field = end.checked_sub(3)?;
    let [name, colon, literal] = tokens.get(field..end)? else {
        return None;
    };
    if name.text != "name"
        || !matches!(colon.text, ":" | "<-")
        || !literal.text.starts_with('"')
        || !literal.blocks_completion(cursor)
        || !in_named_record_list(tokens, field, "shader-constants")
    {
        return None;
    }
    let stage = enclosing_block(
        tokens,
        enclosing_array(tokens, enclosing_block(tokens, field)?)?,
    )?;
    Some((stage, literal))
}

fn capture_override_locations(
    tokens: &[Token<'_>],
    stage: usize,
    workspace: &Workspace<'_>,
) -> Vec<(String, PathBuf, Range<usize>)> {
    let mut owners = vec![stage];
    if let Some(list) = enclosing_array(tokens, stage)
        && list
            .checked_sub(2)
            .and_then(|index| tokens.get(index))
            .is_some_and(|field| field.text == "subpasses")
        && let Some(parent) = enclosing_block(tokens, list)
    {
        owners.push(parent);
    }
    let view = shader_capture_view(tokens, stage);
    let shaders = owners.into_iter().flat_map(|owner| {
        let augment = literal_field_value(tokens, owner, "augment-shader");
        let material =
            capture_record_field(tokens, view.unwrap_or(owner), owner, "override-material")
                .and_then(|record| literal_field_value(tokens, record, "material-shader"));
        augment.into_iter().chain(material)
    });
    let model_shaders = view.into_iter().flat_map(|view| {
        let end = delimited_expression_end(tokens, view).unwrap_or(tokens.len());
        let nodes =
            tokens[view + 1..end]
                .windows(2)
                .enumerate()
                .filter_map(move |(index, pair)| {
                    let open = view + index + 2;
                    (pair[0].text == "Model3D"
                        && pair[1].text == "{"
                        && enclosing_spatial_view(tokens, open) == Some(view))
                    .then_some(open)
                });
        scene_view_rows(tokens, view, "model")
            .unwrap_or_default()
            .into_iter()
            .chain(nodes)
            .filter_map(move |row| capture_record_field(tokens, view, row, "material"))
            .filter_map(|material| literal_field_value(tokens, material, "material-shader"))
    });
    let paths: BTreeSet<_> = shaders
        .chain(model_shaders)
        .filter_map(|asset| {
            let [function, open, literal] = tokens.get(asset..asset + 3)? else {
                return None;
            };
            if function.text != "@material-shader-url" || open.text != "(" {
                return None;
            }
            let name = serde_json::from_str::<String>(literal.text).ok()?;
            Some(normalize(&workspace.entry.parent()?.join(name)))
        })
        .collect();
    paths
        .into_iter()
        .flat_map(|path| {
            let Some(shader) = workspace.load(&path) else {
                return Vec::new();
            };
            let tokens = editor_tokens::scan(&shader);
            tokens
                .windows(2)
                .filter(|pair| pair[0].text == "override" && name(pair[1].text))
                .map(|pair| (pair[1].text.to_owned(), path.clone(), pair[1].range.clone()))
                .collect()
        })
        .collect()
}

pub(in crate::completion) fn capture_constant_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let (stage, literal) = capture_constant_context(tokens, cursor)?;
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let names: BTreeSet<_> = capture_override_locations(tokens, stage, workspace)
        .into_iter()
        .map(|(name, _, _)| name)
        .filter(|name| name.starts_with(prefix))
        .collect();
    Some(
        names
            .into_iter()
            .map(|name| {
                json!({"label": name, "kind": 21, "detail": "WGSL pipeline override",
        "textEdit": {"range": range, "newText": name}})
            })
            .collect(),
    )
}

pub(in crate::completion) fn capture_constant_definition(
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Value> {
    let (stage, literal) = capture_constant_context(tokens, cursor)?;
    let name = serde_json::from_str::<String>(literal.text).ok()?;
    let mut targets: Vec<_> = capture_override_locations(tokens, stage, workspace).into_iter()
        .filter(|(candidate, _, _)| *candidate == name)
        .filter_map(|(_, path, range)| {
            let text = workspace.load(&path)?;
            Some(json!({"uri": workspace.uri(&path)?, "range": Source::new(&text).range(range.start, range.end)}))
        }).collect();
    if targets.len() > 1 {
        Some(json!(targets))
    } else {
        targets.pop()
    }
}

fn capture_pipeline_record(tokens: &[Token<'_>], view: usize, row: usize) -> Option<usize> {
    capture_record_field(tokens, view, row, "pipeline-state")
}

fn capture_record_field(
    tokens: &[Token<'_>],
    view: usize,
    row: usize,
    field: &str,
) -> Option<usize> {
    let mut value = literal_field_value(tokens, row, field)?;
    let mut visited = BTreeSet::new();
    while visited.insert(value) {
        if tokens.get(value + 1)?.text == "{" {
            return Some(value + 1);
        }
        let [root, dot, field] = tokens.get(value..value + 3)? else {
            return None;
        };
        if root.text != "root" || dot.text != "." {
            return None;
        }
        value = component_scene_field(tokens, view, field.text)?;
    }
    None
}

fn named_output_tokens<'a>(
    tokens: &'a [Token<'a>],
    row: usize,
) -> impl Iterator<Item = &'a Token<'a>> {
    scene_view_rows(tokens, row, "color-attachments")
        .unwrap_or_default()
        .into_iter()
        .flat_map(|row| attachment_name_tokens(tokens, row, "name"))
}

fn attachment_name_tokens<'a>(
    tokens: &'a [Token<'a>],
    row: usize,
    field: &str,
) -> impl Iterator<Item = &'a Token<'a>> {
    let mut pending: Vec<_> = literal_field_value(tokens, row, field)
        .into_iter()
        .collect();
    let mut names = Vec::new();
    while let Some(value) = pending.pop() {
        if let Some(token) = tokens
            .get(value)
            .filter(|token| token.quoted() && token.text.len() > 2)
        {
            names.push(token);
        } else if let Some((left, right)) = scene_conditional_arms(tokens, value) {
            pending.extend([right, left]);
        }
    }
    names.into_iter()
}

pub(super) fn named_attachment_tokens<'a>(
    tokens: &'a [Token<'a>],
    row: usize,
    expected: Option<&str>,
) -> impl Iterator<Item = &'a Token<'a>> {
    let colors = scene_view_rows(tokens, row, "color-attachments")
        .into_iter()
        .flatten()
        .filter(move |&output| {
            expected.is_none()
                || expected == Some("color")
                    && scene_row_field(tokens, output, "main")
                        .is_some_and(|main| main.text == "true")
        })
        .flat_map(|output| attachment_name_tokens(tokens, output, "name"));
    let depth_stencil = capture_record_field(tokens, row, row, "depth-stencil-attachment")
        .into_iter()
        .flat_map(move |record| {
            [("depth-name", "depth"), ("stencil-name", "stencil")]
                .into_iter()
                .filter(move |&(_, attachment)| {
                    expected.map_or(attachment != "stencil", |expected| expected == attachment)
                })
                .flat_map(move |(name, _)| attachment_name_tokens(tokens, record, name))
        });
    colors.chain(depth_stencil)
}

pub(super) fn named_capture_row(tokens: &[Token<'_>], view: usize, capture: &str) -> Option<usize> {
    scene_view_rows(tokens, view, "scene-captures")?
        .into_iter()
        .rev()
        .find(|&row| {
            scene_row_string(tokens, row, "name").as_deref() == Some(capture)
                && scene_row_field(tokens, row, "enabled").is_none_or(|value| value.text != "false")
        })
}

pub(super) fn capture_input_attachment(field: &str) -> Option<&'static str> {
    match field {
        "scene-color-capture" | "color-source" => Some("color"),
        "scene-depth-capture" | "depth-source" => Some("depth"),
        "stencil-source" => Some("stencil"),
        _ => None,
    }
}

fn published_capture_path(reference: &str) -> Option<(&str, &str, &str)> {
    let (path, output) = reference
        .strip_prefix(xrack_parser::builtins::CAPTURE_TEXTURE_PREFIX)?
        .rsplit_once('/')?;
    let (producer, capture) = path.rsplit_once('/')?;
    Some((producer, capture, output))
}

fn published_capture_row(
    tokens: &[Token<'_>],
    origin: usize,
    producer: &str,
    capture: &str,
) -> Option<usize> {
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, tokens.last()?.range.end);
    let component = index.component(index.scope_at(origin))?;
    let mut views = tokens.windows(3).enumerate().filter_map(|(field, prefix)| {
        let [key, colon, value] = prefix else {
            return None;
        };
        if key.text != "texture-source"
            || !matches!(colon.text, ":" | "<-")
            || !serde_json::from_str::<String>(value.text).is_ok_and(|name| name == producer)
        {
            return None;
        }
        let scope = index.scope_at(key.range.start);
        (index.component(scope) == Some(component)
            && matches!(
                index.scopes[scope].role,
                Role::Element {
                    kind: "SceneView3D",
                    ..
                }
            ))
        .then(|| enclosing_block(tokens, field))?
    });
    let view = views.next()?;
    if views.next().is_some() {
        return None;
    }
    named_capture_row(tokens, view, capture)
}

pub(in crate::completion) fn published_capture_output_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    let (field_index, field, literal) = scene_item_texture_literal(tokens, cursor)?;
    if !literal.quoted() || cursor <= literal.range.start + literal.text.rfind('/')? {
        return None;
    }
    let reference = serde_json::from_str::<String>(literal.text).ok()?;
    let expected = capture_input_attachment(field.text);
    let (row, output) =
        if let Some((producer, capture, output)) = published_capture_path(&reference) {
            (
                published_capture_row(tokens, literal.range.start, producer, capture)?,
                output,
            )
        } else {
            let _ = expected?;
            let (capture, output) = reference.rsplit_once('/')?;
            let input = enclosing_block(tokens, field_index)?;
            let view = if field.text.starts_with("scene-") {
                input
            } else {
                shader_capture_view(tokens, input)?
            };
            (named_capture_row(tokens, view, capture)?, output)
        };
    let declaration = named_attachment_tokens(tokens, row, expected)
        .find(|name| serde_json::from_str::<String>(name.text).is_ok_and(|name| name == output))?;
    Some(
        json!({"uri": uri, "range": source.range(declaration.range.start + 1, declaration.range.end - 1)}),
    )
}

pub(in crate::completion) fn capture_output_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let field = end.checked_sub(3)?;
    let [name, colon, literal] = tokens.get(field..end)? else {
        return None;
    };
    if name.text != "attachment"
        || !matches!(colon.text, ":" | "<-")
        || !literal.quoted()
        || !literal.blocks_completion(cursor)
    {
        return None;
    }
    let output = serde_json::from_str::<String>(literal.text).ok()?;
    let mut targets: Vec<_> = capture_output_declarations(tokens, field)?
        .into_iter()
        .filter(|name| {
            serde_json::from_str::<String>(name.text).is_ok_and(|value| value == output)
        })
        .map(|declaration| json!({"uri": uri, "range": source.range(declaration.range.start + 1, declaration.range.end - 1)}))
        .collect();
    if targets.len() > 1 {
        Some(json!(targets))
    } else {
        targets.pop()
    }
}

pub(super) fn scene_capture_values(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    view: usize,
    literal: &Token<'_>,
    cursor: usize,
    exclude_row: Option<usize>,
) -> Option<Vec<Value>> {
    if tokens.get(view.checked_sub(1)?)?.text != "SceneView3D" {
        return None;
    }
    let prefix = &literal.text[1..cursor - literal.range.start];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let names: BTreeSet<_> = literal_scene_rows(tokens, view, "scene-captures")
        .into_iter()
        .filter(|&row| {
            exclude_row != Some(row)
                && scene_row_field(tokens, row, "enabled").is_none_or(|value| value.text != "false")
        })
        .filter_map(|row| scene_row_string(tokens, row, "name"))
        .filter(|name| !name.is_empty() && name.starts_with(prefix))
        .collect();
    Some(
        names
            .into_iter()
            .map(|name| {
                let escaped = json!(name).to_string();
                json!({"label": name, "kind": 12, "detail": "Named scene capture",
            "textEdit": {"range": range, "newText": &escaped[1..escaped.len() - 1]}})
            })
            .collect(),
    )
}

pub(super) fn input_capture_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(usize, &'a Token<'a>)> {
    let index = tokens
        .partition_point(|token| token.range.start < cursor)
        .checked_sub(1)?;
    let literal = tokens.get(index)?;
    if !literal.text.starts_with('"') || !literal.blocks_completion(cursor) {
        return None;
    }
    let view = enclosing_block(tokens, index)?;
    if tokens.get(view.checked_sub(1)?)?.text != "SceneView3D" {
        return None;
    }
    let value = literal_field_value(tokens, view, "input-capture")?;
    (!tokens
        .get(value..index)?
        .iter()
        .any(|token| token.text == ";"))
    .then_some((view, literal))
}

pub(super) fn augment_capture_context(
    tokens: &[Token<'_>],
    field: usize,
) -> Option<(usize, usize)> {
    let textures = enclosing_array(tokens, enclosing_block(tokens, field)?)?;
    let [name, colon] = tokens.get(textures.checked_sub(2)?..textures)? else {
        return None;
    };
    if name.text != "augment-textures" || !matches!(colon.text, ":" | "<-") {
        return None;
    }
    let mut capture = enclosing_block(tokens, textures)?;
    if in_named_record_list(tokens, textures, "subpasses") {
        capture = enclosing_block(tokens, enclosing_array(tokens, capture)?)?;
    }
    let captures = enclosing_array(tokens, capture)?;
    let [name, colon] = tokens.get(captures.checked_sub(2)?..captures)? else {
        return None;
    };
    if name.text != "scene-captures" || !matches!(colon.text, ":" | "<-") {
        return None;
    }
    Some((enclosing_block(tokens, captures)?, capture))
}

fn augment_capture_reference<'a>(
    tokens: &'a [Token<'a>],
    cursor: usize,
) -> Option<(usize, &'a Token<'a>)> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let field = end.checked_sub(3)?;
    let [name, colon, literal] = tokens.get(field..end)? else {
        return None;
    };
    if name.text != "capture"
        || !matches!(colon.text, ":" | "<-")
        || !literal.quoted()
        || !literal.blocks_completion(cursor)
    {
        return None;
    }
    let (view, _) = augment_capture_context(tokens, field)?;
    Some((view, literal))
}

pub(in crate::completion) fn input_capture_definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    let (view, literal) = input_capture_reference(tokens, cursor)
        .or_else(|| augment_capture_reference(tokens, cursor))?;
    let name = serde_json::from_str::<String>(literal.text).ok()?;
    let declaration = literal_scene_rows(tokens, view, "scene-captures")
        .into_iter()
        .rev()
        .filter(|&row| {
            scene_row_field(tokens, row, "enabled").is_none_or(|field| field.text != "false")
        })
        .filter_map(|row| scene_row_field(tokens, row, "name"))
        .find(|field| {
            serde_json::from_str::<String>(field.text).is_ok_and(|value| value == name)
        })?;
    Some(
        json!({"uri": uri, "range": source.range(declaration.range.start + 1, declaration.range.end - 1)}),
    )
}
