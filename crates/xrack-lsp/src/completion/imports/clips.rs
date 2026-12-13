//! Resolve reusable animation resources in local or imported XR components.
//! Open buffers take precedence. Only literal tables are eligible for edits.
use super::{
    Target, Workspace,
    edit_records::{Context, Document, Name, body, number},
    rows::{literal_field_value, literal_scene_rows},
};
use crate::{
    completion::{Index, Role, VARIABLE},
    editor_tokens::Token,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Serialize)]
struct Resource {
    #[serde(flatten)]
    label: Name,
    duration: f64,
    channels: Vec<Name>,
    cues: Vec<Value>,
}
#[derive(Serialize)]
struct Library {
    uri: String,
    clips: Vec<Resource>,
}

fn read_name(doc: &Document<'_>, row: usize) -> Option<Name> {
    let at = literal_field_value(&doc.tokens, row, "name")?;
    let token = doc.tokens.get(at)?;
    if !token.quoted() || !matches!(doc.tokens.get(at + 1)?.text, "," | "}") {
        return None;
    }
    let name = serde_json::from_str::<String>(token.text).ok()?;
    Some(Name {
        name,
        range: doc.source.range(token.range.start + 1, token.range.end - 1),
    })
}

fn scalar(doc: &Document<'_>, row: usize, name: &str) -> Option<f64> {
    let pos = literal_field_value(&doc.tokens, row, name)?;
    if !matches!(doc.tokens.get(pos + 1)?.text, "," | "}") {
        return None;
    }
    number(&doc.tokens[pos..=pos])
}

fn resources(
    doc: &Document<'_>,
    open: usize,
    property: &str,
    module: &Path,
    imports: &BTreeMap<String, Target>,
) -> Option<Vec<Resource>> {
    let start = literal_field_value(&doc.tokens, open, property)?;
    if doc.tokens.get(start)?.text != "[" {
        return None;
    }
    // A mixed list may contain another clip supplied by code. Do not
    // diagnose a missing name using only a partial view of the library.
    let mut at = start + 1;
    let mut clips = Vec::new();
    let mut used = BTreeSet::new();
    for row in literal_scene_rows(&doc.tokens, open, property) {
        if row != at + 1 {
            return None;
        }
        at = super::edit_records::end_expression(&doc.tokens, at)?;
        if doc.tokens.get(at)?.text == "," {
            at += 1;
        }
        let kind = imports.get(doc.tokens[row - 1].text)?;
        if kind.name != "AnimationClip" || kind.file != module {
            return None;
        }
        let label = read_name(doc, row)?;
        let duration = scalar(doc, row, "duration")?;
        if duration <= 0. || label.name.is_empty() || !used.insert(label.name.clone()) {
            return None;
        }
        let channels = literal_scene_rows(&doc.tokens, row, "channels")
            .into_iter()
            .filter_map(|index| read_name(doc, index))
            .collect();
        let cues = literal_scene_rows(&doc.tokens, row, "cues")
            .into_iter()
            .filter_map(|i| {
                Some(json!({"time":scalar(doc,i,"time")?,"name":read_name(doc,i)?.name}))
            })
            .collect();
        clips.push(Resource {
            label,
            duration,
            channels,
            cues,
        });
    }
    if doc.tokens.get(at)?.text != "]" || doc.tokens.get(at + 1)?.text != ";" {
        return None;
    }
    Some(clips)
}

impl Context<'_, '_> {
    fn library(&self, owner: usize) -> Option<Library> {
        let (uri, clips) = self.list_source(owner, "ClipSequence", "clips", resources)?;
        Some(Library { uri, clips })
    }

    fn references(&self, cursor: usize, field: &str) -> Option<(String, Vec<Name>, &'static str)> {
        let scope = self.index.scope_at(cursor);
        let (owner, channel) = match self.index.scopes[scope].role {
            Role::RecordValue(ty)
                if field == "clip" && self.imports.get(ty)?.name == "ClipSegment" =>
            {
                (self.index.scopes[scope].parent, false)
            }
            Role::Element { kind, .. }
                if field == "channel" && self.imports.get(kind)?.name == "ClipTrack" =>
            {
                let open = body(self.document, self.index.scopes[scope].body)?;
                let start = literal_field_value(&self.document.tokens, open, "pose")?;
                let [obj, dot, method] = self.document.tokens.get(start..start + 3)? else {
                    return None;
                };
                if dot.text != "." || !matches!(method.text, "pose" | "sample") {
                    return None;
                }
                (self.index.named_element(scope, obj.text)?, true)
            }
            _ => return None,
        };
        let library = self.library(owner)?;
        if channel {
            Some((
                library.uri,
                library
                    .clips
                    .into_iter()
                    .flat_map(|clip| clip.channels)
                    .collect(),
                "Clip channel",
            ))
        } else {
            Some((
                library.uri,
                library.clips.into_iter().map(|clip| clip.label).collect(),
                "Animation clip",
            ))
        }
    }
}

fn reference(
    text: &str,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<(String, Vec<Name>, &'static str)> {
    let i = tokens
        .iter()
        .position(|t| t.blocks_completion(cursor) && t.text.starts_with('"'))?;
    if tokens[i + 1..]
        .iter()
        .find(|t| t.code())
        .is_some_and(|t| !matches!(t.text, "," | "}" | ";"))
    {
        return None;
    }
    let mut prefix = tokens[..i].iter().rev().filter(|t| t.code());
    if !matches!(prefix.next()?.text, ":" | "<-") {
        return None;
    }
    let key = prefix.next()?.text;
    if !matches!(key, "channel" | "clip") {
        return None;
    }
    let document = Document::new(text);
    let code = document
        .tokens
        .iter()
        .filter(|t| t.code())
        .collect::<Vec<_>>();
    let index = Index::new(&code, text.len());
    let imports = workspace.import_targets(&document.tokens);
    Context {
        workspace,
        document: &document,
        index: &index,
        imports: &imports,
    }
    .references(cursor, key)
}

pub(in crate::completion) fn resource_values(
    text: &str,
    source: &crate::analysis::Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let (_, names, detail) = reference(text, tokens, cursor, workspace)
        .or_else(|| super::world::reference(text, tokens, cursor, workspace))?;
    let token = tokens.iter().find(|t| t.blocks_completion(cursor))?;
    let start = token.range.start + 1;
    let range = source.range(start, token.range.end - usize::from(token.quoted()));
    let mut seen = BTreeSet::new();
    Some(names.into_iter().filter_map(|entry|{
        let escaped=serde_json::to_string(&entry.name).ok()?;
        let replacement=&escaped[1..escaped.len()-usize::from(token.quoted())];
        if !replacement.starts_with(&text[start..cursor])||!seen.insert(entry.name.clone()){return None;}
        Some(json!({"label":entry.name,"detail":detail,"kind":VARIABLE,"textEdit":{"range":range,"newText":replacement}}))
    }).collect())
}

pub(in crate::completion) fn resource_definition(
    text: &str,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Value> {
    let (uri, names, _) = reference(text, tokens, cursor, workspace)
        .or_else(|| super::world::reference(text, tokens, cursor, workspace))?;
    let token = tokens.iter().find(|t| t.blocks_completion(cursor))?;
    let name = serde_json::from_str::<String>(token.text).ok()?;
    let mut matches = names
        .into_iter()
        .filter(|n| n.name == name)
        .map(|n| json!({"uri":uri,"range":n.range}))
        .collect::<Vec<_>>();
    match matches.len() {
        0 => None,
        1 => matches.pop(),
        _ => Some(Value::Array(matches)),
    }
}

impl Workspace<'_> {
    pub(crate) fn clip_sequences(&self, text: &str, version: i64) -> Value {
        let document = Document::new(text);
        let code = document
            .tokens
            .iter()
            .filter(|t| t.code())
            .collect::<Vec<_>>();
        let index = Index::new(&code, text.len());
        let imports = self.import_targets(&document.tokens);
        let context = Context {
            workspace: self,
            document: &document,
            index: &index,
            imports: &imports,
        };
        let mut sequences = Vec::new();
        for (i, scope) in index.scopes.iter().enumerate() {
            let Role::Element { kind, id: Some(id) } = scope.role else {
                continue;
            };
            let Some(ty) = imports.get(kind).filter(|t| t.name == "ClipSequence") else {
                continue;
            };
            let Some(parent) = index.component(i).map(|j| &index.scopes[j]) else {
                continue;
            };
            let Role::Component { name, .. } = parent.role else {
                continue;
            };
            let read = || -> Result<Value, &str> {
                let alias = imports
                    .iter()
                    .find_map(|(alias, t)| {
                        (t.file == ty.file && t.name == "ClipSegment").then_some(alias)
                    })
                    .ok_or("Import ClipSegment from the sequence module.")?;
                let library=context.library(i).ok_or("Use inline clips or bind clips to a named library with literal names and durations.")?;
                let open = body(&document, scope.body).ok_or("Finish the sequence declaration.")?;
                let segments = document
                    .table(
                        open,
                        "segments",
                        alias,
                        &["clip", "from", "to", "speed", "overlap"],
                        |name, expr| {
                            if name == "clip" {
                                return match expr {
                                    [t] if t.quoted() => {
                                        Some(Value::String(serde_json::from_str(t.text).ok()?))
                                    }
                                    _ => None,
                                };
                            }
                            Some(json!(number(expr)?))
                        },
                    )
                    .ok_or(
                        "Use an inline list of ClipSegment records with numeric trim positions.",
                    )?;
                Ok(json!({"segments":segments,"library":library}))
            };
            let mut entry = read().unwrap_or_else(|error| json!({"error":error}));
            entry["component"] = json!(name);
            entry["id"] = json!(id);
            entry["label"] = json!(format!("{name} / {id}"));
            entry["insert"] = document.source.range(parent.close, parent.close);
            entry["range"] = document.source.range(
                code[scope.header.start].range.start,
                scope.close.min(text.len()),
            );
            sequences.push(entry);
        }
        json!({"version":version,"sequences":sequences})
    }
}

impl Workspace<'_> {
    pub(crate) fn clip_diagnostics(&self, text: &str) -> Vec<Value> {
        if !text.contains("ClipSequence") || !text.contains("segments") {
            return Vec::new();
        }
        let description = self.clip_sequences(text, 0);
        let mut issues = Vec::new();
        for seq in description["sequences"].as_array().into_iter().flatten() {
            let Some(clips) = seq["library"]["clips"].as_array() else {
                continue;
            };
            let Some(rows) = seq["segments"]["rows"].as_array() else {
                continue;
            };
            let mut available = Some(0.0);
            for row in rows {
                let fields = &row["fields"];
                let mut warn = |field: &str, message: String| {
                    issues.push(json!({
                        "source":"xrack","severity":2,"code":"clip-sequence",
                        "message":message,"range":fields[field]["range"]
                    }))
                };
                let previous = available.take();
                let Some(name) = fields["clip"]["value"].as_str() else {
                    continue;
                };
                let Some(duration) = clips
                    .iter()
                    .find(|c| c["name"] == name)
                    .and_then(|c| c["duration"].as_f64())
                else {
                    warn("clip", format!("Unknown animation clip '{name}'"));
                    continue;
                };
                let read = |key: &str| fields[key]["value"].as_f64();
                let (Some(from), Some(to), Some(speed), Some(overlap)) =
                    (read("from"), read("to"), read("speed"), read("overlap"))
                else {
                    continue;
                };
                if !(0.0..=duration).contains(&from)
                    || !(0.0..=duration).contains(&to)
                    || from == to
                {
                    warn(
                        if !(0.0..=duration).contains(&from) {
                            "from"
                        } else {
                            "to"
                        },
                        format!("Use distinct source times in 0 to {duration} seconds"),
                    );
                    continue;
                }
                let span = (to - from).abs() / speed;
                if speed <= 0.0 || span <= 0.0 || !span.is_finite() {
                    warn(
                        "speed",
                        "Use a positive speed. Swap from and to for reverse playback.".into(),
                    );
                    continue;
                }
                if overlap < 0.0 || overlap >= span || previous.is_some_and(|n| overlap > n) {
                    warn("overlap","Overlap must fit the previous free interval and be shorter than this segment.".into());
                    continue;
                }
                available = Some(span - overlap);
            }
        }
        issues
    }
}
