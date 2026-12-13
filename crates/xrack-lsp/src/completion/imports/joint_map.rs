//! Editable locations and the two asset catalogs for the joint-map webview.
//! All ranges refer to the same unsaved, versioned document.
use super::{
    Workspace,
    animation::animation_mesh_path,
    metadata::scene_metadata,
    rows::{enclosing_block, literal_field_value},
};
use crate::{
    analysis::Source,
    completion::{Index, Role},
    editor_tokens::{self, Token},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MAX_JOINTS: usize = 512;

fn catalog(path: &str, workspace: &Workspace<'_>) -> Result<Value, String> {
    let metadata = scene_metadata(path, workspace)
        .ok_or_else(|| format!("Cannot read the local glTF metadata for {path}"))?;
    let nodes = metadata.scene_node_addresses().map_err(str::to_owned)?;
    if nodes.is_empty() || nodes.len() > MAX_JOINTS {
        return Err(format!(
            "Open a rig with 1 to {MAX_JOINTS} nodes per scene."
        ));
    }
    let mut counts = BTreeMap::new();
    for node in &nodes {
        *counts.entry(node.name).or_insert(0usize) += 1;
    }
    let joints = nodes
        .iter()
        .map(|node| {
            let selector = if !node.name.is_empty()
                && !node.name.starts_with(['#', '/'])
                && counts.get(node.name) == Some(&1)
            {
                node.name.to_owned()
            } else {
                format!("#{}", node.source)
            };
            json!({"id":node.source,"name":node.name,"selector":selector,"path":node.path,
            "parent":node.parent.map(|index|nodes[index].source),"mesh":node.has_mesh})
        })
        .collect::<Vec<_>>();
    Ok(json!({"file":path,"joints":joints,"clips":metadata.animation_selectors()}))
}

fn field(source: &Source<'_>, token: &Token<'_>, value: Value) -> Value {
    json!({"value":value,"expected":token.text,"range":source.range(token.range.start,token.range.end)})
}

fn literal_rows(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    start: usize,
    kind: &str,
) -> Option<Value> {
    let mut pos = start;
    if tokens.get(pos)?.text != "[" {
        return None;
    }
    pos += 1;
    let mut rows = Vec::new();
    while tokens.get(pos)?.text != "]" {
        let first = tokens.get(pos)?;
        if first.text != kind || tokens.get(pos + 1)?.text != "{" || rows.len() >= MAX_JOINTS {
            return None;
        }
        pos += 2;
        let mut fields = BTreeMap::new();
        while tokens.get(pos)?.text != "}" {
            let key = tokens.get(pos)?.text;
            if tokens.get(pos + 1)?.text != ":" {
                return None;
            }
            let token = tokens.get(pos + 2)?;
            let value = match key {
                "source-node" | "target-node" if token.quoted() => {
                    Value::String(serde_json::from_str(token.text).ok()?)
                }
                "translation-scale" if token.code() => {
                    let scale = token.text.parse::<f64>().ok()?;
                    if !scale.is_finite() || scale < 0. {
                        return None;
                    }
                    json!(scale)
                }
                _ => return None,
            };
            if fields.insert(key, field(source, token, value)).is_some() {
                return None;
            }
            pos += 3;
            match tokens.get(pos)?.text {
                "," => pos += 1,
                "}" => {}
                _ => return None,
            }
        }
        let end = tokens[pos].range.end;
        pos += 1;
        let comma = if tokens.get(pos)?.text == "," {
            let token = &tokens[pos];
            pos += 1;
            Some(source.range(token.range.start, token.range.end))
        } else if tokens.get(pos)?.text == "]" {
            None
        } else {
            return None;
        };
        rows.push(json!({"source":fields.get("source-node")?,"target":fields.get("target-node")?,
            "scale":fields.get("translation-scale")?,"range":source.range(first.range.start,end),"comma":comma}));
    }
    if tokens.get(pos + 1)?.text != ";" {
        return None;
    }
    let close = tokens[pos].range.start;
    Some(
        json!({"kind":kind,"rows":rows,"range":source.range(tokens[start].range.start,tokens[pos].range.end),
        "end":source.range(close,close)}),
    )
}

fn binding<'a>(tokens: &'a [Token<'a>], row: usize, property: &str) -> Option<&'a [Token<'a>]> {
    let start = literal_field_value(tokens, row, property)?;
    let end = tokens[start..].iter().position(|token| token.text == ";")?;
    Some(&tokens[start..start + end])
}

// Only copy validated numeric constructors into the isolated preview.
// Never evaluate arbitrary source expressions in the editor.
fn alignment(tokens: &[Token<'_>], row: usize) -> Option<Value> {
    let Some(mut expr) = binding(tokens, row, "alignment") else {
        return Some(json!({"kind":"identity"}));
    };
    if let [root, dot, member] = expr
        && root.text == "root"
        && dot.text == "."
    {
        let parent = enclosing_block(tokens, row)?;
        expr = binding(tokens, parent, member.text)?;
    }
    let mut numbers = Vec::new();
    let mut pattern = String::new();
    let mut negative = false;
    for token in expr {
        if token.text == "-" && !negative {
            negative = true;
            continue;
        }
        if let Ok(n) = token.text.parse::<f64>() {
            if !n.is_finite() {
                return None;
            }
            numbers.push(if negative { -n } else { n });
            pattern.push('@');
            negative = false;
        } else if negative {
            return None;
        } else {
            pattern.push_str(token.text);
        }
    }
    let kind = match pattern.as_str() {
        "Quaternion3D.identity()" => "identity",
        "Quaternion3D.new(@,@,@,@)" => "quaternion",
        "Quaternion3D.from-axis-angle(Vector3D.new(@,@,@),@)" => "axis",
        _ => return None,
    };
    Some(json!({"kind":kind,"values":numbers}))
}

impl Workspace<'_> {
    pub(crate) fn joint_maps(&self, text: &str, version: i64) -> Value {
        let source = Source::new(text);
        let tokens = editor_tokens::scan(text)
            .into_iter()
            .filter(|t| t.code() || t.quoted())
            .collect::<Vec<_>>();
        let code = tokens.iter().filter(|t| t.code()).collect::<Vec<_>>();
        let index = Index::new(&code, text.len());
        let imports = self.import_targets(&tokens);
        let mut maps = Vec::new();
        for (i, scope) in index.scopes.iter().enumerate() {
            let Role::Element { kind, id } = scope.role else {
                continue;
            };
            let Some(controller) = imports
                .get(kind)
                .filter(|target| target.name == "AnimationRetarget3D")
            else {
                continue;
            };
            let Some(Role::Component { name, .. }) =
                index.component(i).map(|c| index.scopes[c].role)
            else {
                continue;
            };
            let Ok(row) = tokens.binary_search_by_key(&scope.body, |t| t.range.end) else {
                continue;
            };
            let label = format!("{name} / {}", id.unwrap_or(kind));
            let read = || -> Result<Value, String> {
                let record = imports
                    .iter()
                    .find_map(|(alias, target)| {
                        (target.name == "JointMap3D" && target.file == controller.file)
                            .then_some(alias)
                    })
                    .ok_or("Import JointMap3D alongside AnimationRetarget3D to edit the map.")?;
                let array=literal_field_value(&tokens,row,"mapping").and_then(|at|literal_rows(&source,&tokens,at,record))
                    .ok_or("This editor needs an inline mapping list with literal joint names and nonnegative translation scales.")?;
                let rig = |url, asset| -> Result<Value, String> {
                    let path = animation_mesh_path(&tokens, row, url, asset).ok_or_else(|| {
                        format!("Use a local @mesh-url or MeshLoader3D for {url}.")
                    })?;
                    catalog(&path, self)
                };
                let from = rig("source", "source-asset")?;
                let to = rig("target", "target-asset")?;
                let clip = super::rows::scene_row_string(&tokens, row, "clip-name");
                Ok(
                    json!({"label":label,"source":from,"target":to,"mapping":array,"alignment":alignment(&tokens,row),"clip":clip}),
                )
            };
            let mut map = read().unwrap_or_else(|message| json!({"label":label,"error":message}));
            map["range"] = source.range(
                code[scope.header.start].range.start,
                scope.close.min(text.len()),
            );
            maps.push(map);
        }
        json!({"version":version,"maps":maps})
    }
}
