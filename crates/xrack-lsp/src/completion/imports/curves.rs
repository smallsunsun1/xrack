//! Bind editable tracks to their authored timeline and component.
//! Never infer clock membership from a similar name or a computed expression.
use super::{
    Workspace,
    edit_records::{Document, number},
};
use crate::{
    completion::{Index, Role},
    editor_tokens::Token,
};
use serde_json::{Value, json};

fn literal(name: &str, expr: &[Token<'_>], ty: &str) -> Option<Value> {
    match (name, expr) {
        ("time" | "value" | "incoming" | "outgoing" | "weight", _) => Some(json!(number(expr)?)),
        ("name", [token]) if token.quoted() => {
            Some(Value::String(serde_json::from_str(token.text).ok()?))
        }
        ("enabled", [token]) => Some(json!(token.text.parse::<bool>().ok()?)),
        ("curve" | "mode", [head, colon, tag])
            if head.text == ty
                && colon.text == "::"
                && match name {
                    "curve" => matches!(tag.text, "Hold" | "Linear" | "Smooth" | "Cubic"),
                    _ => matches!(tag.text, "Override" | "Additive" | "Multiply"),
                } =>
        {
            Some(json!(tag.text))
        }
        _ => None,
    }
}

impl Document<'_> {
    fn bound_time(&self, open: usize, clock: &str) -> bool {
        let Some((a, b)) = self.expression(open, "time") else {
            return false;
        };
        self.tokens[a - 1].text == "<-"
            && matches!(&self.tokens[a..b],[owner,dot,property]
            if owner.text==clock && dot.text=="." && property.text=="time")
    }
}

impl Workspace<'_> {
    pub(crate) fn curves(&self, text: &str, version: i64) -> Value {
        let doc = Document::new(text);
        let code = doc.tokens.iter().filter(|t| t.code()).collect::<Vec<_>>();
        let index = Index::new(&code, text.len());
        let imports = self.import_targets(&doc.tokens);
        let elements = index
            .scopes
            .iter()
            .enumerate()
            .filter_map(|(i, node)| {
                let Role::Element { kind, id: Some(id) } = node.role else {
                    return None;
                };
                let def = imports.get(kind)?;
                if !matches!(
                    def.name.as_str(),
                    "AnimationTimeline" | "FloatTrack" | "FloatMixer"
                ) {
                    return None;
                }
                let body = doc
                    .tokens
                    .binary_search_by_key(&node.body, |t| t.range.end)
                    .ok()?;
                Some((
                    index.component(i)?,
                    id,
                    def,
                    body,
                    doc.source.range(
                        code[node.header.start].range.start,
                        node.close.min(text.len()),
                    ),
                ))
            })
            .collect::<Vec<_>>();
        let mut timelines = Vec::new();
        for (parent, clock, source, body, span) in &elements {
            if source.name != "AnimationTimeline" {
                continue;
            }
            let component = &index.scopes[*parent];
            let Role::Component { name, .. } = component.role else {
                continue;
            };
            let alias = |ty: &str| {
                imports.iter().find_map(|(id, target)| {
                    (target.file == source.file && target.name == ty).then_some(id.as_str())
                })
            };
            let duration = doc.expression(*body, "duration").and_then(|(a, b)| {
                let value = number(&doc.tokens[a..b])?;
                doc.field(&doc.tokens[a..b], Some(json!(value)))
            });
            let cues = alias("AnimationCue").and_then(|ty| {
                doc.table(*body, "cues", ty, &["time", "name"], |n, e| {
                    literal(n, e, "")
                })
            });
            let mut tracks = Vec::new();
            let mut mixers = Vec::new();
            let curve = alias("TrackCurve");
            let blend = alias("TrackBlend");
            for (owner, id, def, open, range) in &elements {
                if owner != parent || def.file != source.file {
                    continue;
                }
                if def.name == "FloatTrack" && doc.bound_time(*open, clock) {
                    let table = alias("CurveKey").and_then(|ty| {
                        doc.table(
                            *open,
                            "keys",
                            ty,
                            &["time", "value", "incoming", "outgoing", "curve"],
                            |n, e| literal(n, e, curve.unwrap_or("")),
                        )
                    });
                    tracks.push(json!({"id":id,"range":range,"table":table}));
                } else if def.name == "FloatMixer" {
                    let table = alias("FloatLayer").and_then(|ty| {
                        doc.table(
                            *open,
                            "layers",
                            ty,
                            &["name", "mode", "value", "weight", "enabled"],
                            |n, e| literal(n, e, blend.unwrap_or("")),
                        )
                    });
                    mixers.push(json!({"id":id,"range":range,"table":table}));
                }
            }
            let mut item = json!({"id":clock,"label":format!("{name} / {clock}"),"component":name,
                "duration":duration,"cues":cues,"curve":curve,"blend":blend,"range":span,
                "insert":doc.source.range(component.close,component.close)});
            if tracks.is_empty() {
                item["error"] = json!(format!(
                    "Bind a named FloatTrack with time <- {clock}.time;"
                ));
            } else if tracks.len() + mixers.len() > 64 {
                item["error"] = json!("Open up to 64 tracks and mixers in one editor.");
            } else {
                item["tracks"] = Value::Array(tracks);
                item["mixers"] = Value::Array(mixers);
            }
            timelines.push(item);
        }
        json!({"version":version,"timelines":timelines})
    }
}
