use super::*;
/// Expand templates before interpreting geometry, preserving instance properties
/// and relocating a template's local tile IDs into the owning map.
pub(super) fn expand(map: &mut Value, root: &FsPath, dir: &FsPath) -> Result<()> {
    let mut tilesets = BTreeMap::new();
    for layer in items(map, "tilesets")? {
        let url = text(layer, "source");
        if !url.is_empty() {
            tilesets.insert(resolve(root, dir, url)?, id(layer, "firstgid")?);
        }
    }
    let mut templates = BTreeMap::<String, Value>::new();
    let mut rows = vec![map];
    let mut expanded = 0usize;
    while let Some(row) = rows.pop() {
        if let Some(children) = row.get_mut("objects").and_then(Value::as_array_mut) {
            for o in children {
                let name = text(o, "template").to_owned();
                if name.is_empty() {
                    continue;
                }
                if !templates.contains_key(&name) {
                    let file = resolve(root, dir, &name)?;
                    let template = document(&file)?;
                    let mut defaults = template
                        .get("object")
                        .cloned()
                        .ok_or("Missing template object")?;
                    if !defaults.is_object() || defaults.get("template").is_some() {
                        return Err("Invalid or nested object template".into());
                    }
                    if defaults.get("gid").is_some() {
                        let tile = id(&defaults, "gid")?;
                        let set = &template["tileset"];
                        let src = resolve(root, folder(&file), text(set, "source"))?;
                        let first = tilesets
                            .get(&src)
                            .ok_or("Map must reference the template tileset")?;
                        let local = (tile & 0x0fff_ffff)
                            .checked_sub(id(set, "firstgid")?)
                            .ok_or("Template tile precedes its tileset")?;
                        let gid = first
                            .checked_add(local)
                            .filter(|v| *v < 1 << 28)
                            .ok_or("Invalid template tile")?;
                        defaults["gid"] = Value::from(gid | (tile & 0xf000_0000));
                    }
                    templates.insert(name.clone(), defaults);
                }
                let mut merged = templates[&name].clone();
                let mut props = properties(&merged)?;
                props.extend(properties(o)?);
                merged
                    .as_object_mut()
                    .ok_or("Bad object")?
                    .extend(o.as_object().ok_or("Bad instance")?.clone());
                merged["properties"] = Value::Array(
                    props
                        .into_iter()
                        .map(|(n, v)| serde_json::json!({"name":n,"value":v}))
                        .collect(),
                );
                merged["xr_template"] = Value::String(name);
                expanded = expanded.saturating_add(merged.to_string().len());
                if expanded > 64 << 20 {
                    return Err("Expanded object templates exceed 64 MiB".into());
                }
                *o = merged;
            }
        }
        if let Some(layers) = row.get_mut("layers").and_then(Value::as_array_mut) {
            rows.extend(layers.iter_mut());
        }
    }
    Ok(())
}
pub(super) fn shape(m: &Value, proj: Projection) -> Result<ObjectShape> {
    if m.get("template").is_some() && m.get("xr_template").is_none() {
        return Err("Open the map with a project root to load object templates".into());
    }
    if m.get("gid").is_some() {
        return Ok(ObjectShape::Tile(
            proj.tile(id(m, "gid")?)
                .ok_or("Tile object has an empty GID")?,
        ));
    }
    for name in ["polygon", "polyline"] {
        if !m[name].is_null() {
            let v = items(m, name)?.iter().map(xy).collect::<Result<_>>()?;
            return Ok(if name == "polygon" {
                ObjectShape::Polygon(v)
            } else {
                ObjectShape::Polyline(v)
            });
        }
    }
    if !m["text"].is_null() {
        return serde_json::from_value(m["text"].clone())
            .map(ObjectShape::Text)
            .map_err(|e| e.to_string());
    }
    Ok(if m["ellipse"] == true {
        ObjectShape::Ellipse
    } else if m["point"] == true {
        ObjectShape::Point
    } else {
        ObjectShape::Rectangle
    })
}
pub(super) fn basis(m: &Value, p: Projection) -> Transform {
    if p.layout.kind != GridKind::Isometric
        || p.stagger.is_some()
        || m.get("gid").is_some()
        || m.get("text").is_some()
    {
        return Transform::default();
    }
    let ratio = p.layout.size[0] * 0.5 / p.layout.size[1];
    Transform {
        x: [ratio, 0.5],
        y: [-ratio, 0.5],
        offset: [0.; 2],
    }
}
