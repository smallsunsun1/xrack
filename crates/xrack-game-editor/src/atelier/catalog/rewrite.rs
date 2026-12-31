//! Rewrite typed path fields only. Coincident object names, shader text,
//! dialog strings and arbitrary properties remain untouched.
use super::*;
use serde_json::Value;
use xrack_game::stage2d;
pub(super) fn relative(base: &str, to: &str) -> String {
    let a = base
        .split('/')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>();
    let b = to.split('/').collect::<Vec<_>>();
    let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut path = vec![".."; a.len() - shared];
    path.extend_from_slice(&b[shared..]);
    path.join("/")
}
struct Rewrite<'a> {
    mapping: &'a BTreeMap<String, String>,
    seen: BTreeSet<String>,
}
impl Rewrite<'_> {
    fn replace(&mut self, v: &mut Value) {
        if let Some(key) = v.as_str()
            && let Some(next) = self.mapping.get(key)
        {
            self.seen.insert(key.into());
            *v = Value::String(next.clone());
        }
    }
    fn field(&mut self, v: &mut Value, key: &str) {
        if let Some(field) = v.get_mut(key) {
            self.replace(field);
        }
    }
    fn material(&mut self, v: &mut Value) {
        for k in ["normal", "opacity", "packed", "emission"] {
            self.field(v, k);
        }
    }
    fn outputs(&mut self, v: &mut Value) {
        if let Some(outputs) = v.get_mut("outputs").and_then(Value::as_array_mut) {
            for out in outputs {
                for path in ["/Sprite/sheet/image", "/Mesh/asset"] {
                    if let Some(v) = out.pointer_mut(path) {
                        self.replace(v);
                    }
                }
            }
        }
    }
    fn tiled(&mut self, v: &mut Value) {
        for key in ["source", "image", "template"] {
            self.field(v, key);
        }
        if let Some(p) = v.get_mut("properties").and_then(Value::as_array_mut) {
            for prop in p {
                if prop.get("type").and_then(Value::as_str) == Some("file") {
                    self.field(prop, "value");
                }
            }
        }
        for list in ["tilesets", "layers", "tiles", "objects"] {
            if let Some(items) = v.get_mut(list).and_then(Value::as_array_mut) {
                for item in items {
                    self.tiled(item);
                }
            }
        }
        for key in ["tileset", "object"] {
            if let Some(o) = v.get_mut(key) {
                self.tiled(o);
            }
        }
    }
}
fn list<'a>(v: &'a mut Value, k: &str) -> impl Iterator<Item = &'a mut Value> {
    v.get_mut(k)
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
}
pub(super) fn document(
    kind: &str,
    input: &[u8],
    names: &BTreeMap<String, String>,
) -> Result<Vec<u8>> {
    if matches!(kind, "tmx" | "tsx" | "tx") {
        return xrack_resources::remap_tiled_xml(input, names);
    }
    let mut v: Value = serde_json::from_slice(input).map_err(|e| e.to_string())?;
    let mut rw = Rewrite {
        mapping: names,
        seen: BTreeSet::new(),
    };
    match kind {
        "xrstage" => {
            for a in list(&mut v, "actors") {
                rw.field(a, "atlas");
            }
            for c in list(&mut v, "casts") {
                rw.field(c, "skill");
            }
            for k in ["map", "background"] {
                rw.field(&mut v, k);
            }
            if let Some(q) = v.pointer_mut("/water/file") {
                rw.replace(q);
            }
            if let Some(g) = v.get_mut("geometry").and_then(Value::as_object_mut) {
                for p in g.values_mut() {
                    rw.field(p, "file");
                }
            }
        }
        "xrskill" => {
            for k in ["graph", "class"] {
                rw.field(&mut v, k);
            }
            for c in list(&mut v, "cues") {
                if let Some(s) = c.pointer_mut("/action/Sound/file") {
                    rw.replace(s);
                }
            }
        }
        "xrvfx" | "xreffect" | "xrspec" | "xrvfxlib" => {
            if let Some(imports) = v.get_mut("imports").and_then(Value::as_object_mut) {
                for p in imports.values_mut() {
                    rw.replace(p);
                }
            }
            for e in list(&mut v, "emitters") {
                rw.outputs(e);
            }
            if let Some(defs) = v.get_mut("templates").and_then(Value::as_object_mut) {
                for e in defs.values_mut() {
                    rw.outputs(e);
                }
            }
        }
        "xrsprite" => {
            rw.field(&mut v, "source");
            if let Some(layers) = v
                .pointer_mut("/recipe/layers")
                .and_then(Value::as_object_mut)
            {
                for layer in layers.values_mut() {
                    rw.field(layer, "material_file");
                    if let Some(mat) = layer.get_mut("material") {
                        rw.material(mat);
                    }
                }
            }
        }
        "xrm2d" => rw.material(&mut v),
        "xrworld" => {
            for k in ["atlas", "light_map"] {
                rw.field(&mut v, k);
            }
            for p in list(&mut v, "irradiance") {
                rw.field(p, "file");
            }
            for c in list(&mut v, "chunks") {
                if let Some(f) = c.get_mut(1) {
                    rw.replace(f);
                }
            }
        }
        "tmj" | "tsj" | "tj" => rw.tiled(&mut v),
        "gltf" => {
            for section in ["buffers", "images"] {
                for a in list(&mut v, section) {
                    rw.field(a, "uri");
                }
            }
        }
        _ => return Err(format!("Restore the original file for {kind}")),
    }
    if rw.seen.len() != names.len() {
        return Err("Missing asset path field".into());
    }
    let bytes = serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?;
    match kind {
        "xrstage" => {
            stage2d::Scene::decode(&bytes)?;
        }
        "xrskill" => {
            stage2d::Skill::decode(&bytes)?;
        }
        _ => {}
    }
    if bytes.len() > 64 << 20 {
        return Err("Repaired manifest exceeds 64 MiB".into());
    }
    Ok(bytes)
}
