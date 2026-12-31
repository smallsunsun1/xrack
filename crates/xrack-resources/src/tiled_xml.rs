//! Adapt native Tiled XML to the format consumed by the stage importer.

use roxmltree::{Document, Node, ParsingOptions};
use serde_json::{Map, Number, Value, json};
use std::path::Path;

const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;
const MAX_CELLS: usize = 4 * 1024 * 1024;

pub fn normalize_tiled_xml(path: &Path) -> Result<String, String> {
    let bytes = xrack_assets::files::read_asset(path, "Tiled XML")?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err("Tiled XML exceeds the import size limit".into());
    }
    let xml = std::str::from_utf8(&bytes).map_err(|_| "Tiled XML must be UTF-8")?;
    let document = Document::parse_with_options(
        xml.trim_start_matches('\u{feff}'),
        ParsingOptions {
            nodes_limit: 150_000,
            ..ParsingOptions::default()
        },
    )
    .map_err(|error| format!("Invalid Tiled XML: {error}"))?;
    let root = document.root_element();
    let data = if root.has_tag_name("map") {
        map(root)?
    } else if root.has_tag_name("tileset") {
        tileset(root)?
    } else if root.has_tag_name("template") {
        let mut result = Fields::new();
        if let Some(set) = children(root, "tileset").next() {
            result.insert("tileset".into(), Value::Object(tileset(set)?));
        }
        let o = children(root, "object")
            .next()
            .ok_or("Missing Tiled template object")?;
        result.insert("object".into(), Value::Object(marker(o)?));
        result
    } else {
        return Err("Expected a Tiled map, tileset or template".into());
    };
    Ok(Value::Object(data).to_string())
}

/// Patch external file fields while preserving unrelated XML formatting,
/// object names, embedded tile data and comments in artist-owned maps.
pub fn remap_tiled_xml(
    bytes: &[u8],
    names: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<u8>, String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err("Tiled XML exceeds the import size limit".into());
    }
    let input = std::str::from_utf8(bytes).map_err(|_| "Tiled XML must be UTF-8")?;
    let xml = input.trim_start_matches('\u{feff}');
    let doc = Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 150_000,
            ..ParsingOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let mut ranges = vec![];
    let mut used = std::collections::BTreeSet::new();
    for elem in doc.descendants().filter(|n| n.is_element()) {
        let field = match elem.tag_name().name() {
            "tileset" | "image" => "source",
            "object" => "template",
            "property" if elem.attribute("type") == Some("file") => "value",
            _ => continue,
        };
        let (old, range) = if let Some(a) = elem.attribute_node(field) {
            (a.value(), a.range_value())
        } else if field == "value"
            && elem.children().count() == 1
            && let Some(body) = elem.first_child().filter(|t| t.is_text())
        {
            (body.text().unwrap_or_default(), body.range())
        } else {
            continue;
        };
        let Some(next) = names.get(old) else {
            continue;
        };
        let value = next
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;");
        used.insert(old);
        ranges.push((range, value));
    }
    if used.len() != names.len() {
        return Err("Missing Tiled reference fields".into());
    }
    let mut out = input[..input.len() - xml.len()].to_owned();
    let mut cursor = 0;
    for (range, next) in ranges {
        out.push_str(
            xml.get(cursor..range.start)
                .ok_or("Invalid XML attribute range")?,
        );
        out.push_str(&next);
        cursor = range.end;
    }
    out.push_str(xml.get(cursor..).ok_or("Invalid XML range")?);
    if out.len() > MAX_FILE_BYTES {
        return Err("Patched Tiled document too large".into());
    }
    Document::parse_with_options(
        out.trim_start_matches('\u{feff}'),
        ParsingOptions {
            nodes_limit: 150_000,
            ..ParsingOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;
    Ok(out.into_bytes())
}
type Fields = Map<String, Value>;

fn children<'a, 'input>(
    node: Node<'a, 'input>,
    tag: &'a str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(move |child| child.has_tag_name(tag))
}

fn text(node: Node<'_, '_>) -> String {
    node.children()
        .filter(Node::is_text)
        .filter_map(|child| child.text())
        .collect()
}

fn fields(
    node: Node<'_, '_>,
    strings: &[&str],
    integers: &[&str],
    decimals: &[&str],
    flags: &[&str],
) -> Result<Fields, String> {
    let mut data = Fields::new();
    for &name in strings {
        if let Some(value) = node.attribute(name) {
            data.insert(name.into(), Value::String(value.into()));
        }
    }
    let invalid = |name| format!("Invalid {name} on <{}>", node.tag_name().name());
    for &name in integers {
        if let Some(value) = node.attribute(name) {
            let number = value.parse::<i64>().map_err(|_| invalid(name))?;
            data.insert(name.into(), Value::Number(number.into()));
        }
    }
    for &name in decimals {
        if let Some(value) = node.attribute(name) {
            let number = value.parse::<f64>().ok().and_then(Number::from_f64);
            data.insert(
                name.into(),
                Value::Number(number.ok_or_else(|| invalid(name))?),
            );
        }
    }
    for &name in flags {
        if let Some(value) = node.attribute(name) {
            let flag = match value {
                "0" => false,
                "1" => true,
                _ => return Err(invalid(name)),
            };
            data.insert(name.into(), Value::Bool(flag));
        }
    }
    Ok(data)
}

fn attach_properties(node: Node<'_, '_>, data: &mut Fields) -> Result<(), String> {
    let mut properties = Vec::new();
    for group in children(node, "properties") {
        for property in children(group, "property") {
            let Some(name) = property.attribute("name") else {
                continue;
            };
            let kind = property.attribute("type").unwrap_or("string");
            if matches!(
                name,
                "xr_role" | "xr_plane" | "xr_mode" | "xr_collision" | "tag"
            ) && kind != "string"
            {
                return Err(format!("Tiled property {name:?} must be a string"));
            }
            let text = property
                .attribute("value")
                .map_or_else(|| text(property), str::to_owned);
            let error = || format!("Invalid {kind} property {name}");
            let value = match kind {
                "float" => Number::from_f64(text.parse().map_err(|_| error())?)
                    .map(Value::Number)
                    .ok_or_else(error)?,
                "int" | "object" => json!(text.parse::<i64>().map_err(|_| error())?),
                "bool" => match text.as_str() {
                    "true" | "1" => json!(true),
                    "false" | "0" => json!(false),
                    _ => return Err(error()),
                },
                _ => Value::String(text),
            };
            properties.push(json!({"name":name,"type":kind,"value":value}));
        }
    }
    if !properties.is_empty() {
        data.insert("properties".into(), Value::Array(properties));
    }
    Ok(())
}

fn map(root: Node<'_, '_>) -> Result<Fields, String> {
    let mut data = fields(
        root,
        &["orientation", "staggeraxis", "staggerindex", "renderorder"],
        &[
            "width",
            "height",
            "tilewidth",
            "tileheight",
            "hexsidelength",
        ],
        &["parallaxoriginx", "parallaxoriginy"],
        &["infinite"],
    )?;
    attach_properties(root, &mut data)?;
    let mut layers = Vec::new();
    let mut tilesets = Vec::new();
    for node in root.children().filter(Node::is_element) {
        match node.tag_name().name() {
            "tileset" => tilesets.push(Value::Object(tileset(node)?)),
            "layer" | "objectgroup" | "group" | "imagelayer" => {
                layers.push(Value::Object(layer(node)?));
            }
            _ => {}
        }
    }
    data.insert("layers".into(), Value::Array(layers));
    data.insert("tilesets".into(), Value::Array(tilesets));
    Ok(data)
}

fn tileset(node: Node<'_, '_>) -> Result<Fields, String> {
    let mut data = fields(
        node,
        &["source", "name", "objectalignment"],
        &[
            "firstgid",
            "tilewidth",
            "tileheight",
            "columns",
            "tilecount",
            "margin",
            "spacing",
        ],
        &[],
        &[],
    )?;
    data.insert("type".into(), json!("tileset"));
    if let Some(image) = children(node, "image").next() {
        if let Some(source) = image.attribute("source") {
            data.insert("image".into(), json!(source));
        }
        if let Some(trans) = image.attribute("trans") {
            data.insert("transparentcolor".into(), json!(trans));
        }
    }
    if let Some(offset) = children(node, "tileoffset").next() {
        data.insert(
            "tileoffset".into(),
            Value::Object(fields(offset, &[], &["x", "y"], &[], &[])?),
        );
    }
    let mut tiles = Vec::new();
    for tile in children(node, "tile") {
        let mut entry = fields(tile, &[], &["id"], &[], &[])?;
        attach_properties(tile, &mut entry)?;
        if let Some(animation) = children(tile, "animation").next() {
            let frames = children(animation, "frame")
                .map(|f| fields(f, &[], &["duration", "tileid"], &[], &[]))
                .collect::<Result<Vec<_>, _>>()?;
            entry.insert("animation".into(), json!(frames));
        }
        if let Some(objects) = children(tile, "objectgroup").next() {
            entry.insert("objectgroup".into(), Value::Object(layer(objects)?));
        }
        if let Some(image) = children(tile, "image")
            .next()
            .and_then(|n| n.attribute("source"))
        {
            entry.insert("image".into(), json!(image));
        }
        if entry.len() > 1 {
            tiles.push(Value::Object(entry));
        }
    }
    if !tiles.is_empty() {
        data.insert("tiles".into(), Value::Array(tiles));
    }
    Ok(data)
}

fn layer(node: Node<'_, '_>) -> Result<Fields, String> {
    if node.ancestors().take(65).count() > 64 {
        return Err("Too many nested Tiled layers".into());
    }
    let tag = node.tag_name().name();
    let mut data = fields(
        node,
        &["tintcolor", "mode"],
        &["id", "width", "height", "x", "y"],
        &["offsetx", "offsety", "opacity", "parallaxx", "parallaxy"],
        &["visible", "repeatx", "repeaty"],
    )?;
    if tag == "imagelayer"
        && let Some(image) = children(node, "image").next()
    {
        if let Some(name) = image.attribute("source") {
            data.insert("image".into(), json!(name));
        }
        if let Some(trans) = image.attribute("trans") {
            data.insert("transparentcolor".into(), json!(trans));
        }
    }
    let kind = if tag == "layer" { "tilelayer" } else { tag };
    data.insert("type".into(), json!(kind));
    data.insert("name".into(), json!(node.attribute("name").unwrap_or("")));
    attach_properties(node, &mut data)?;
    if tag == "group" {
        let items = node
            .children()
            .filter(|v| {
                matches!(
                    v.tag_name().name(),
                    "group" | "tilelayer" | "objectgroup" | "layer" | "imagelayer"
                )
            })
            .map(layer)
            .collect::<Result<Vec<_>, _>>()?;
        data.insert("layers".into(), json!(items));
    } else if tag == "objectgroup" {
        let objects = children(node, "object")
            .map(|object| marker(object).map(Value::Object))
            .collect::<Result<Vec<_>, _>>()?;
        data.insert("objects".into(), Value::Array(objects));
    } else if tag == "layer" {
        let mut sources = children(node, "data");
        let source = sources.next().ok_or("Tiled tile layer is missing <data>")?;
        if sources.next().is_some() {
            return Err("Tiled tile layer has more than one <data> element".into());
        }
        if children(source, "chunk").next().is_some() {
            data.extend(fields(source, &["encoding", "compression"], &[], &[], &[])?);
            let mut chunks = Vec::new();
            for c in children(source, "chunk") {
                let mut chunk = fields(c, &[], &["x", "y", "width", "height"], &[], &[])?;
                chunk.extend(layer_data(source, c)?);
                chunks.push(chunk);
            }
            data.insert("chunks".into(), json!(chunks));
        } else {
            data.extend(layer_data(source, source)?);
        }
    }
    Ok(data)
}

fn marker(node: Node<'_, '_>) -> Result<Fields, String> {
    let mut data = fields(
        node,
        &["name", "class", "type", "template"],
        &["id", "gid"],
        &["x", "y", "width", "height", "rotation"],
        &["visible"],
    )?;
    if children(node, "point").next().is_some() {
        data.insert("point".into(), json!(true));
    }
    for shape in ["ellipse", "polygon", "polyline", "text"] {
        if let Some(child) = children(node, shape).next() {
            if shape == "text" {
                let mut style = Fields::new();
                for a in child.attributes() {
                    style.insert(a.name().to_owned(), json!(a.value()));
                }
                style.insert("text".into(), json!(text(child)));
                data.insert("text".into(), Value::Object(style));
                continue;
            }
            if let Some(raw) = child.attribute("points") {
                let mut points = Vec::new();
                for part in raw.split_whitespace() {
                    let (x, y) = part.split_once(',').ok_or("Bad polygon coordinate")?;
                    points.push(json!({"x":x.parse::<f32>().map_err(|_|"Invalid Tiled X coordinate")?,"y":y.parse::<f32>().map_err(|_|"Invalid Tiled Y coordinate")?}));
                }
                data.insert(shape.into(), json!(points));
            } else {
                data.insert(shape.into(), json!(true));
            }
        }
    }
    attach_properties(node, &mut data)?;
    Ok(data)
}

fn layer_data(node: Node<'_, '_>, payload: Node<'_, '_>) -> Result<Fields, String> {
    let mut data = Fields::new();
    let value = match node.attribute("encoding") {
        Some("base64") => {
            data = fields(node, &["encoding", "compression"], &[], &[], &[])?;
            Value::String(text(payload))
        }
        Some("csv") if node.attribute("compression").is_none() => {
            let source = text(payload);
            let source = source.trim();
            gids(source.strip_suffix(',').unwrap_or(source).split(','))?
        }
        None if node.attribute("compression").is_none() => {
            gids(children(payload, "tile").map(|tile| tile.attribute("gid").unwrap_or("0")))?
        }
        _ => return Err("Use XML tiles, CSV, or base64 for Tiled layer data".into()),
    };
    data.insert("data".into(), value);
    Ok(data)
}

fn gids<'a>(values: impl Iterator<Item = &'a str>) -> Result<Value, String> {
    let mut result = Vec::new();
    for value in values {
        if result.len() == MAX_CELLS {
            return Err("Tiled tile layer exceeds the 4M cell import limit".into());
        }
        let id = value
            .trim()
            .parse::<u32>()
            .map_err(|_| "Invalid global tile ID in Tiled XML")?;
        result.push(json!(id));
    }
    Ok(Value::Array(result))
}
