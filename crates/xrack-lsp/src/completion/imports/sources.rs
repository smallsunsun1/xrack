//! Map preview geometry, section planes and scene nodes back to source ranges.

use super::rows::{
    component_scene_field, delimited_expression_end, literal_field_value, scene_component,
    scene_object_mesh, scene_row_field, scene_row_string, scene_rows,
};
use crate::analysis::Source;
use crate::editor_tokens::{self, Token, name};
use serde_json::{Value, json};

fn scene_source_viewport_id<'a>(tokens: &'a [Token<'a>], kind: usize) -> Option<&'a Token<'a>> {
    let [id, separator] = tokens.get(kind.checked_sub(2)?..kind)? else {
        return None;
    };
    (separator.text == ":=").then_some(id)
}

pub(super) fn scene_source_view(
    tokens: &[Token<'_>],
    component: &str,
    viewport: Option<&str>,
) -> Option<usize> {
    let mut views = tokens.windows(2).enumerate().filter_map(|(index, pair)| {
        if pair[0].text != "SceneView3D"
            || pair[1].text != "{"
            || scene_component(tokens, index + 1)?.1 != component
        {
            return None;
        }
        let label = scene_source_viewport_id(tokens, index).map(|token| token.text);
        (label == viewport).then_some(index + 1)
    });
    let view = views.next()?;
    if views.next().is_some() {
        return None;
    }
    Some(view)
}

const EULER_PREFIX: &[&str] = &[
    "Quaternion3D",
    ".",
    "from-euler",
    "(",
    "Vector3D",
    ".",
    "new",
    "(",
];

const EULER_AXES: [&str; 3] = ["pitch", "yaw", "roll"];

const EULER_SUFFIX: &[&str] = &[")", ")"];

pub(crate) fn scene_object_source(
    text: &str,
    component: &str,
    viewport: Option<&str>,
    object: &str,
) -> Option<Value> {
    let tokens: Vec<_> = editor_tokens::scan(text)
        .into_iter()
        .filter(|token| token.code() || token.quoted())
        .collect();
    let view = scene_source_view(&tokens, component, viewport)?;
    if let Some((node, id)) = spatial_source_node(&tokens, view, object) {
        return Some(spatial_source_info(text, &tokens, view, node, id));
    }
    let rows = scene_rows(&tokens, view, "model", true)?;
    let mut matches = rows.into_iter().filter(|&row| {
        literal_field_value(&tokens, row, "id").is_some_and(|index| {
            matches!(tokens.get(index + 1).map(|t| t.text), Some("," | "}"))
                && scene_row_string(&tokens, row, "id").as_deref() == Some(object)
        })
    });
    let row = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let id = scene_row_field(&tokens, row, "id")?;
    let source = Source::new(text);
    let uses_orientation = literal_field_value(&tokens, row, "orientation").is_some();
    let fields = [
        "x", "y", "z", "yaw", "pitch", "roll", "scale-x", "scale-y", "scale-z",
    ]
    .into_iter()
    .filter(|field| !uses_orientation || !EULER_AXES.contains(field))
    .filter_map(|field| {
        let start = literal_field_value(&tokens, row, field)?;
        let negative = tokens.get(start)?.text == "-";
        let number = start + usize::from(negative);
        if !matches!(tokens.get(number + 1)?.text, "," | "}") {
            return None;
        }
        let literal = tokens.get(number)?.text;
        if !literal.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return None;
        }
        let value: f64 = literal.parse().ok()?;
        if !value.is_finite() {
            return None;
        }
        let start = tokens[start].range.start;
        let end = tokens[number].range.end;
        if negative
            && !text[start + 1..tokens[number].range.start]
                .trim()
                .is_empty()
        {
            return None;
        }
        Some(json!({
            "name": field,
            "range": source.range(start, end),
            "literal": &text[start..end],
            "value": if negative { -value } else { value },
        }))
    })
    .chain(spatial_literal_fields(
        text,
        &source,
        &tokens,
        row,
        "orientation",
        EULER_PREFIX,
        EULER_AXES,
        EULER_SUFFIX,
    ))
    .collect::<Vec<_>>();
    Some(json!({
        "range": source.range(id.range.start + 1, id.range.end - 1),
        "fields": fields,
        "quaternionRotation": uses_orientation,
        "asset": scene_object_mesh(text, &source, &tokens, view, row),
    }))
}

/// An imported viewport carries the interpreter's source location for each
/// declaration. Require that exact location and a matching authored node ID.
pub(crate) fn scene_object_source_at(
    text: &str,
    line: usize,
    column: usize,
    object: &str,
) -> Option<Value> {
    let offset = source_location_offset(text, line, column)?;
    let label = object.rsplit('/').next()?;
    let tokens: Vec<_> = editor_tokens::scan(text)
        .into_iter()
        .filter(|token| token.code() || token.quoted())
        .collect();
    let (index, [id, _, _, _]) =
        tokens
            .array_windows()
            .enumerate()
            .find(|(_, [id, separator, kind, open])| {
                id.range.start == offset
                    && id.text == label
                    && separator.text == ":="
                    && is_spatial_source_kind(kind.text)
                    && open.text == "{"
            })?;
    let node = index + 3;
    delimited_expression_end(&tokens, node)?;
    Some(spatial_source_info(text, &tokens, node, node, id))
}

fn source_location_offset(text: &str, line: usize, column: usize) -> Option<usize> {
    if line == 0 {
        return None;
    }
    let mut lines = text.split_inclusive('\n');
    let mut start = 0;
    for _ in 1..line {
        start += lines.next()?.len();
    }
    let column = lines.next()?.char_indices().nth(column.checked_sub(1)?)?.0;
    Some(start + column)
}

/// Locate the plane that produced a cap, keeping computed sources read-only.
pub(crate) fn scene_section_source(
    text: &str,
    component: Option<&str>,
    viewport: Option<&str>,
    location: Option<(usize, usize)>,
    row: Option<usize>,
    equation: [f64; 4],
) -> Option<Value> {
    let tokens: Vec<_> = editor_tokens::scan(text)
        .into_iter()
        .filter(|token| token.code() || token.quoted())
        .collect();
    let view = if let Some((line, column)) = location {
        let offset = source_location_offset(text, line, column)?;
        tokens.windows(2).enumerate().find_map(|(index, pair)| {
            if pair[0].text != "SceneView3D" || pair[1].text != "{" {
                return None;
            }
            let id = scene_source_viewport_id(&tokens, index);
            (id.map(|id| id.text) == viewport
                && (pair[0].range.start == offset || id.is_some_and(|id| id.range.start == offset)))
            .then_some(index + 1)
        })?
    } else {
        scene_source_view(&tokens, component?, viewport)?
    };
    let (owner, point_member, normal_member) = if let Some(row) = row {
        (literal_section_row(&tokens, view, row)?, "point", "normal")
    } else {
        (view, "section-point", "section-normal")
    };
    let point_token = tokens.get(literal_field_value(&tokens, owner, point_member)?)?;
    let source = Source::new(text);
    let range = source.range(point_token.range.start, point_token.range.end);
    let fields = spatial_literal_fields(
        text,
        &source,
        &tokens,
        owner,
        point_member,
        &["Point3D", ".", "new", "("],
        ["x", "y", "z"],
        &[")"],
    );
    let normal = spatial_literal_fields(
        text,
        &source,
        &tokens,
        owner,
        normal_member,
        &["Vector3D", ".", "new", "("],
        ["x", "y", "z"],
        &[")"],
    );
    let literal_values = |fields: &[Value]| {
        let [x, y, z] = fields else { return None };
        Some([
            x["value"].as_f64()?,
            y["value"].as_f64()?,
            z["value"].as_f64()?,
        ])
    };
    let Some(edit) = literal_values(&fields)
        .zip(literal_values(&normal))
        .and_then(|(point, normal)| {
            let scale = normal.into_iter().map(f64::abs).fold(0.0, f64::max);
            if scale == 0.0 {
                return None;
            }
            let normal = normal.map(|value| value / scale);
            let norm = normal
                .into_iter()
                .map(|value| value * value)
                .sum::<f64>()
                .sqrt();
            let normal = normal.map(|value| value / norm);
            let offset = point
                .into_iter()
                .zip(normal)
                .map(|(p, n)| p * n)
                .sum::<f64>();
            let [a, b, c] = normal;
            // Compare against the runtime plane to avoid editing a declaration
            // whose underlying model row was changed by a running callback.
            let matches = [a, b, c, -offset]
                .into_iter()
                .zip(equation)
                .all(|(authored, live)| {
                    (authored - live).abs()
                        <= f64::from(f32::EPSILON) * 4.0 * authored.abs().max(1.0)
                });
            matches.then_some((normal, offset))
        })
    else {
        return Some(json!({"range": range, "fields": []}));
    };
    let (normal, offset) = edit;
    Some(json!({
        "range": range,
        "fields": fields,
        "normal": normal,
        "offset": offset,
    }))
}

fn literal_section_row(tokens: &[Token<'_>], view: usize, row: usize) -> Option<usize> {
    let mut array = literal_field_value(tokens, view, "section-planes")?;
    if tokens.get(array)?.text == "root" {
        let [dot, member, end] = tokens.get(array + 1..array + 4)? else {
            return None;
        };
        if dot.text != "." || !name(member.text) || !matches!(end.text, ";" | "}") {
            return None;
        }
        array = component_scene_field(tokens, view, member.text)?;
    }
    if tokens.get(array)?.text != "[" {
        return None;
    }
    let end = delimited_expression_end(tokens, array)?;
    if !matches!(tokens.get(end)?.text, ";" | "}") {
        return None;
    }
    // A mixed array with conditionals or record references has no direct
    // mapping from a live row to an authored record literal.
    let mut at = array + 1;
    let mut found = None;
    let mut index = 0;
    while at < end - 1 {
        if !name(tokens.get(at)?.text) || tokens.get(at + 1)?.text != "{" {
            return None;
        }
        if index == row {
            found = Some(at + 1);
        }
        at = delimited_expression_end(tokens, at + 1)?;
        if tokens.get(at)?.text == "," {
            at += 1;
        } else if at != end - 1 {
            return None;
        }
        index += 1;
    }
    found
}

fn is_spatial_source_kind(kind: &str) -> bool {
    xrack_parser::builtins::ItemKind::from_name(kind).is_some_and(|kind| kind.is_spatial())
}

fn spatial_source_info(
    text: &str,
    tokens: &[Token<'_>],
    view: usize,
    node: usize,
    id: &Token<'_>,
) -> Value {
    let source = Source::new(text);
    let fields = [
        (
            "position",
            &["Point3D", ".", "new", "("][..],
            ["x", "y", "z"],
            &[")"][..],
        ),
        (
            "scale",
            &["Vector3D", ".", "new", "("][..],
            ["scale-x", "scale-y", "scale-z"],
            &[")"][..],
        ),
        (
            "size",
            &["Vector3D", ".", "new", "("][..],
            ["size-x", "size-y", "size-z"],
            &[")"][..],
        ),
        ("orientation", EULER_PREFIX, EULER_AXES, EULER_SUFFIX),
    ]
    .into_iter()
    .filter(|(member, ..)| *member != "size" || tokens[node - 1].text == "CollisionShape3D")
    .flat_map(|(member, prefix, names, suffix)| {
        spatial_literal_fields(text, &source, tokens, node, member, prefix, names, suffix)
    })
    .collect::<Vec<_>>();
    let bindings = [
        "position",
        "orientation",
        "scale",
        "size",
        "mesh",
        "material",
        "material-slots",
    ]
    .into_iter()
    .filter(|name| {
        literal_field_value(tokens, node, name).is_some_and(|value| tokens[value - 1].text == "<-")
    })
    .collect::<Vec<_>>();
    json!({
        "range": source.range(id.range.start, id.range.end),
        "fields": fields,
        "quaternionRotation": true,
        "asset": scene_object_mesh(text, &source, tokens, view, node),
        "bindings": bindings,
    })
}

fn spatial_source_node<'a, 't>(
    tokens: &'t [Token<'a>],
    mut parent: usize,
    object: &str,
) -> Option<(usize, &'t Token<'a>)> {
    let mut names = object.split('/').peekable();
    while let Some(segment) = names.next() {
        if !name(segment) {
            return None;
        }
        let end = delimited_expression_end(tokens, parent)?;
        let mut at = parent + 1;
        let mut found = None;
        while at < end - 1 {
            if let Some([id, separator, kind, open]) = tokens.get(at..at + 4)
                && id.text == segment
                && separator.text == ":="
                && open.text == "{"
                && is_spatial_source_kind(kind.text)
            {
                if found.replace((at + 3, id)).is_some() {
                    return None;
                }
                at = delimited_expression_end(tokens, at + 3)?;
            } else if matches!(tokens[at].text, "{" | "[" | "(") {
                at = delimited_expression_end(tokens, at)?;
            } else {
                at += 1;
            }
        }
        let (node, id) = found?;
        if names.peek().is_none() {
            return Some((node, id));
        }
        parent = node;
    }
    None
}

fn spatial_literal_fields(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    node: usize,
    member: &str,
    prefix: &[&str],
    names: [&str; 3],
    suffix: &[&str],
) -> Vec<Value> {
    let Some(start) = literal_field_value(tokens, node, member) else {
        return Vec::new();
    };
    if !tokens
        .iter()
        .skip(start)
        .take(prefix.len())
        .map(|token| token.text)
        .eq(prefix.iter().copied())
    {
        return Vec::new();
    }
    let mut at = start + prefix.len();
    let mut fields = Vec::new();
    for (index, name) in names.into_iter().enumerate() {
        let segment = at;
        while tokens
            .get(at)
            .is_some_and(|token| !matches!(token.text, "," | ")" | "}" | ";"))
        {
            if matches!(tokens[at].text, "(" | "[" | "{") {
                let Some(end) = delimited_expression_end(tokens, at) else {
                    return Vec::new();
                };
                at = end;
            } else {
                at += 1;
            }
        }
        if index < 2 && tokens.get(at).is_none_or(|token| token.text != ",") {
            return Vec::new();
        }
        if let Some(literal) = tokens.get(segment..at) {
            let numeric = match literal {
                [value] => Some((false, value)),
                [sign, value] if sign.text == "-" => Some((true, value)),
                _ => None,
            };
            if let Some((negative, value)) = numeric
                && value.code()
                && let Ok(number) = value.text.parse::<f64>()
                && number.is_finite()
            {
                let start = tokens[segment].range.start;
                let end = value.range.end;
                if !negative || text[start + 1..value.range.start].trim().is_empty() {
                    fields.push(json!({
                        "name": name, "range": source.range(start, end),
                        "literal": &text[start..end], "value": if negative { -number } else { number },
                    }));
                }
            }
        }
        if index < 2 {
            at += 1;
        }
    }
    if tokens
        .iter()
        .skip(at)
        .take(suffix.len())
        .map(|token| token.text)
        .eq(suffix.iter().copied())
        && tokens
            .get(at + suffix.len())
            .is_some_and(|token| matches!(token.text, ";" | "}" | ","))
    {
        fields
    } else {
        Vec::new()
    }
}
