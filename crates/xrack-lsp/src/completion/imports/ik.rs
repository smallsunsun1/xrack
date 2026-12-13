//! IK controllers in a versioned buffer. Only numeric constructors are
//! writable. All other inputs are inspected by the running interpreter.
use super::{
    Workspace,
    edit_records::{Document, number},
};
use crate::{
    completion::{Index, Role},
    editor_tokens::Token,
};
use serde_json::{Value, json};

fn coordinates(expr: &[Token<'_>], ty: &str) -> Option<Value> {
    let [kind, dot, new, left, args @ .., right] = expr else {
        return None;
    };
    if kind.text != ty
        || dot.text != "."
        || new.text != "new"
        || left.text != "("
        || right.text != ")"
    {
        return None;
    }
    let mut result = Vec::new();
    for part in args.split(|t| t.text == ",") {
        let n = if ty == "Point2D" {
            let (last, prefix) = part.split_last()?;
            if last.text == "px" {
                number(prefix)?
            } else {
                let value = last.text.strip_suffix("px")?.parse::<f64>().ok()?;
                if !value.is_finite() {
                    return None;
                }
                match prefix {
                    [] => value,
                    [minus] if minus.text == "-" => -value,
                    _ => return None,
                }
            }
        } else {
            number(part)?
        };
        result.push(n);
    }
    (result.len() == if ty == "Point2D" { 2 } else { 3 }).then(|| json!(result))
}

fn literal(name: &str, expr: &[Token<'_>], curve: &str, spatial: bool) -> Option<Value> {
    match (name, expr) {
        ("time", _) => Some(json!(number(expr)?)),
        ("target", _) => coordinates(expr, if spatial { "Point3D" } else { "Point2D" }),
        ("bend-direction", _) => coordinates(expr, "Vector3D"),
        ("clockwise", [value]) => Some(json!(value.text.parse::<bool>().ok()?)),
        ("event", [value]) if value.quoted() => {
            Some(json!(serde_json::from_str::<String>(value.text).ok()?))
        }
        ("curve", [kind, colon, tag])
            if kind.text == curve
                && colon.text == "::"
                && matches!(tag.text, "Linear" | "Smooth" | "Hold") =>
        {
            Some(json!(tag.text))
        }
        _ => None,
    }
}

impl Document<'_> {
    fn ik_input(&self, parent: usize, body: usize, name: &str, spatial: bool) -> Option<Value> {
        let (start, end) = self.expression(body, name)?;
        let expr = self.tokens.get(start..end)?;
        let source = match expr {
            [root, dot, prop] if root.text == "root" && dot.text == "." => {
                let (a, b) = self.expression(parent, prop.text)?;
                self.tokens.get(a..b)?
            }
            _ => expr,
        };
        let mut field = self.field(source, literal(name, source, "", spatial))?;
        field["preview"] = self.field(expr, None)?;
        field["binding"] = self.field(&self.tokens[start - 1..start], None)?;
        Some(field)
    }
}

impl Workspace<'_> {
    pub(crate) fn ik_timelines(&self, text: &str, version: i64) -> Value {
        let doc = Document::new(text);
        let code = doc.tokens.iter().filter(|t| t.code()).collect::<Vec<_>>();
        let index = Index::new(&code, text.len());
        let imports = self.import_targets(&doc.tokens);
        let mut rigs = Vec::new();
        for (i, scope) in index.scopes.iter().enumerate() {
            let Role::Element { kind, id } = scope.role else {
                continue;
            };
            let Some(owner) = imports.get(kind) else {
                continue;
            };
            let (track, spatial) = match owner.name.as_str() {
                "IKTrack2D" => (true, false),
                "IKTrack3D" => (true, true),
                "TwoBoneIK2D" => (false, false),
                "TwoBoneIK3D" => (false, true),
                _ => continue,
            };
            let Some(parent) = index.component(i).map(|n| &index.scopes[n]) else {
                continue;
            };
            let Role::Component { name, .. } = parent.role else {
                continue;
            };
            let token_at = |pos| doc.tokens.binary_search_by_key(&pos, |t| t.range.end).ok();
            let alias = |name: &str| {
                imports.iter().find_map(|(key, target)| {
                    (target.name == name && target.file == owner.file).then_some(key.as_str())
                })
            };
            let bend = if spatial {
                "bend-direction"
            } else {
                "clockwise"
            };
            let read = || -> Result<Value, &str> {
                let body = token_at(scope.body).ok_or("Finish the controller declaration.")?;
                if id.is_none() {
                    return Err("Give the IK controller an ID to inspect the pose.");
                }
                if track {
                    let curve = alias("IKCurve").ok_or("Import IKCurve from the IK module.")?;
                    let key = alias(if spatial { "IKKey3D" } else { "IKKey2D" })
                        .ok_or("Import the matching IK key type.")?;
                    let keys = doc
                        .table(
                            body,
                            "keys",
                            key,
                            &["time", "target", bend, "curve", "event"],
                            |field, expr| literal(field, expr, curve, spatial),
                        )
                        .ok_or("Use an inline keys list with numeric times and up to 512 keys.")?;
                    return Ok(json!({"keys":keys,"curve":curve}));
                }
                let root = token_at(parent.body).ok_or("Finish the parent declaration.")?;
                let mut fields = json!({});
                for field in ["target", bend] {
                    if let Some(input) = doc.ik_input(root, body, field, spatial) {
                        fields[field] = input;
                    }
                }
                Ok(json!({"fields":fields}))
            };
            let mut rig = read().unwrap_or_else(|error| json!({"error":error}));
            rig["id"] = json!(id);
            rig["label"] = json!(format!(
                "{name} / {} · {}",
                id.unwrap_or(kind),
                if spatial { "3D" } else { "2D" }
            ));
            rig["component"] = json!(name);
            rig["spatial"] = json!(spatial);
            rig["track"] = json!(track);
            rig["insert"] = doc.source.range(parent.close, parent.close);
            rig["range"] = doc.source.range(
                code[scope.header.start].range.start,
                scope.close.min(text.len()),
            );
            rigs.push(rig);
        }
        json!({"version":version,"rigs":rigs})
    }
}
