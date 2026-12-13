//! Inline animation tables in a specific, unsaved source revision. Keep
//! expressions opaque so editing an edge cannot replace its live guard.
use super::{Workspace, edit_records::Document};
use crate::{
    completion::{Index, Role},
    editor_tokens::Token,
};
use serde_json::{Value, json};

const STATE_FIELDS: &[&str] = &["id", "clip", "looping", "rate"];
const EDGE_FIELDS: &[&str] = &["from", "to", "on", "enabled", "priority", "blend"];

fn string(token: &Token<'_>) -> Option<String> {
    token
        .quoted()
        .then(|| serde_json::from_str(token.text).ok())?
}

fn value(key: &str, expr: &[Token<'_>], trigger: &str) -> Option<Value> {
    match (key, expr) {
        ("id" | "clip" | "from" | "to", [one]) => Some(Value::String(string(one)?)),
        ("looping" | "enabled", [one]) => Some(Value::Bool(one.text.parse().ok()?)),
        ("on", [ty, colon, tag])
            if ty.text == trigger && colon.text == "::" && tag.text == "Finished" =>
        {
            Some(json!({"kind":"finished"}))
        }
        ("on", [ty, colon, tag, l, arg, r])
            if ty.text == trigger
                && colon.text == "::"
                && tag.text == "Signal"
                && l.text == "("
                && r.text == ")" =>
        {
            Some(json!({"kind":"signal", "signal":string(arg)?}))
        }
        ("rate" | "blend" | "priority", _) => {
            let number = match expr {
                [one] => one.text.to_owned(),
                [sign, one] if sign.text == "-" => format!("-{}", one.text),
                _ => return None,
            };
            if key == "priority" {
                // The webview must not round a signed 64-bit priority.
                Some(Value::String(number.parse::<i64>().ok()?.to_string()))
            } else {
                let n = number.parse::<f64>().ok()?;
                n.is_finite().then(|| json!(n))
            }
        }
        _ => None,
    }
}

impl Document<'_> {
    fn references(&self, index: &Index<'_>, graph: usize) -> Vec<Value> {
        self.tokens
            .windows(6)
            .enumerate()
            .filter_map(|(i, call)| {
                if call[1].text != "."
                    || !matches!(call[2].text, "start" | "named")
                    || call[3].text != "("
                    || call[5].text != ")"
                    || (i > 0 && self.tokens[i - 1].text == ".")
                {
                    return None;
                }
                let scope = index.scope_at(call[0].range.start);
                let receiver = match call[0].text {
                    "self" => index.element(scope)?,
                    id => index.named_element(scope, id)?,
                };
                if receiver != graph {
                    return None;
                }
                self.field(&call[4..5], Some(Value::String(string(&call[4])?)))
            })
            .collect()
    }
}

impl Workspace<'_> {
    pub(crate) fn animation_graphs(&self, text: &str, version: i64) -> Value {
        let doc = Document::new(text);
        let code = doc.tokens.iter().filter(|t| t.code()).collect::<Vec<_>>();
        let index = Index::new(&code, text.len());
        let imports = self.import_targets(&doc.tokens);
        let mut graphs = Vec::new();
        for (i, scope) in index.scopes.iter().enumerate() {
            let Role::Element { kind, id } = scope.role else {
                continue;
            };
            let Some(controller) = imports.get(kind).filter(|t| t.name == "GameAnimationGraph")
            else {
                continue;
            };
            let Some(parent) = index.component(i).map(|n| &index.scopes[n]) else {
                continue;
            };
            let Role::Component { name, .. } = parent.role else {
                continue;
            };
            let Ok(body) = doc
                .tokens
                .binary_search_by_key(&scope.body, |t| t.range.end)
            else {
                continue;
            };
            let alias = |name: &str| {
                imports.iter().find_map(|(key, target)| {
                    (target.file == controller.file && target.name == name).then_some(key.as_str())
                })
            };
            let read = || -> Result<Value, &str> {
                let trigger = alias("AnimationTransitionOn")
                    .ok_or("Import AnimationTransitionOn from the graph module.")?;
                let states = doc
                    .table(
                        body,
                        "states",
                        alias("AnimationState").ok_or("Import AnimationState.")?,
                        STATE_FIELDS,
                        |name, expr| value(name, expr, trigger),
                    )
                    .ok_or("Use an inline states list with literal IDs, up to 512 records.")?;
                let edge = alias("AnimationTransition").ok_or("Import AnimationTransition.")?;
                let transitions = doc.table(body, "transitions", edge, EDGE_FIELDS, |name,expr|value(name,expr,trigger))
                    .ok_or("Use an inline transitions list with literal from and to fields, up to 512 records.")?;
                let references = doc.references(&index, i);
                Ok(
                    json!({"states":states,"transitions":transitions,"trigger":trigger,"references":references}),
                )
            };
            let mut graph = read().unwrap_or_else(|error| json!({"error":error}));
            graph["label"] = json!(format!("{name} / {}", id.unwrap_or(kind)));
            graph["component"] = json!(name);
            graph["id"] = json!(id);
            graph["range"] = doc.source.range(
                code[scope.header.start].range.start,
                scope.close.min(text.len()),
            );
            graphs.push(graph);
        }
        json!({"version":version,"graphs":graphs})
    }
}
