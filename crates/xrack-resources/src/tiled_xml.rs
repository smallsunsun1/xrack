//! Adapt native Tiled XML to the format consumed by the stage importer.

use roxmltree::{Document, Node, ParsingOptions};
use serde_json::{Map, Number, Value, json};
use std::path::Path;

const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_CELLS: usize = 4096;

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
    } else {
        return Err("Expected a Tiled <map> or <tileset> document".into());
    };
    Ok(Value::Object(data).to_string())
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
            let Some(name @ ("xr_role" | "xr_plane" | "xr_mode" | "xr_collision" | "tag")) =
                property.attribute("name")
            else {
                continue;
            };
            if property.attribute("type").unwrap_or("string") != "string" {
                return Err(format!("Tiled property {name:?} must be a string"));
            }
            let value = property
                .attribute("value")
                .map_or_else(|| text(property), str::to_owned);
            properties.push(json!({ "name": name, "value": value }));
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
        &["orientation"],
        &["width", "height", "tilewidth", "tileheight"],
        &[],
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
        &["source"],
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
        if children(tile, "animation")
            .any(|animation| children(animation, "frame").next().is_some())
        {
            // The stage importer only needs to know which source tiles are animated.
            entry.insert("animation".into(), json!([{}]));
        }
        if entry.contains_key("animation") || entry.contains_key("properties") {
            tiles.push(Value::Object(entry));
        }
    }
    if !tiles.is_empty() {
        data.insert("tiles".into(), Value::Array(tiles));
    }
    Ok(data)
}

fn layer(node: Node<'_, '_>) -> Result<Fields, String> {
    let tag = node.tag_name().name();
    let mut data = fields(
        node,
        &["tintcolor", "mode"],
        &["width", "height", "x", "y"],
        &["offsetx", "offsety", "opacity", "parallaxx", "parallaxy"],
        &["visible"],
    )?;
    let kind = if tag == "layer" { "tilelayer" } else { tag };
    data.insert("type".into(), json!(kind));
    data.insert("name".into(), json!(node.attribute("name").unwrap_or("")));
    attach_properties(node, &mut data)?;
    if tag == "objectgroup" {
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
            data.insert("chunks".into(), json!(true));
        } else {
            data.extend(layer_data(source)?);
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
        &[],
    )?;
    data.insert(
        "point".into(),
        json!(children(node, "point").next().is_some()),
    );
    for shape in ["ellipse", "polygon", "polyline", "text"] {
        if children(node, shape).next().is_some() {
            data.insert(shape.into(), json!(true));
        }
    }
    attach_properties(node, &mut data)?;
    Ok(data)
}

fn layer_data(node: Node<'_, '_>) -> Result<Fields, String> {
    let mut data = Fields::new();
    let value = match node.attribute("encoding") {
        Some("base64") => {
            data = fields(node, &["encoding", "compression"], &[], &[], &[])?;
            Value::String(text(node))
        }
        Some("csv") if node.attribute("compression").is_none() => {
            let source = text(node);
            let source = source.trim();
            gids(source.strip_suffix(',').unwrap_or(source).split(','))?
        }
        None if node.attribute("compression").is_none() => {
            gids(children(node, "tile").map(|tile| tile.attribute("gid").unwrap_or("0")))?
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
            return Err("Tiled tile layers support at most 4096 cells".into());
        }
        let id = value
            .trim()
            .parse::<u32>()
            .map_err(|_| "Invalid global tile ID in Tiled XML")?;
        result.push(json!(id));
    }
    Ok(Value::Array(result))
}
