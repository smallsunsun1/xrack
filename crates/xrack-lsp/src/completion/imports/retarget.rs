//! Authoring checks for literal joint maps. Dynamic bindings are validated
//! by AnimationRetarget3D when both assets have finished loading.
use super::{
    Workspace,
    animation::animation_mesh_path,
    metadata::scene_metadata,
    rows::{literal_field_value, literal_scene_rows},
};
use crate::{
    analysis::Source,
    completion::{Index, Role},
    editor_tokens::{self, Token},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

struct Rig {
    selectors: BTreeMap<String, Option<usize>>,
    parents: Vec<Option<usize>>,
}

impl Rig {
    fn load(path: &str, workspace: &Workspace<'_>) -> Option<Self> {
        let metadata = scene_metadata(path, workspace)?;
        let nodes = metadata.scene_node_addresses().ok()?;
        let mut selectors = BTreeMap::new();
        let mut parents = Vec::with_capacity(nodes.len());
        for (i, node) in nodes.into_iter().enumerate() {
            parents.push(node.parent);
            selectors.insert(format!("#{}", node.source), Some(i));
            let name = if node.name.starts_with(['#', '/']) {
                ""
            } else {
                node.name
            };
            for key in [node.path.as_str(), name] {
                if key.is_empty() {
                    continue;
                }
                selectors
                    .entry(key.to_string())
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(i));
            }
        }
        Some(Self { selectors, parents })
    }

    fn resolve(&self, name: &str) -> Option<usize> {
        if let Some(number) = name.strip_prefix('#') {
            let index = number.parse::<usize>().ok()?;
            return self.selectors.get(&format!("#{index}")).copied().flatten();
        }
        self.selectors.get(name).copied().flatten()
    }

    fn mapped_parent(&self, node: usize, rows: &BTreeMap<usize, usize>) -> Option<usize> {
        let mut cursor = self.parents[node];
        while let Some(i) = cursor {
            if let Some(&row) = rows.get(&i) {
                return Some(row);
            }
            cursor = self.parents[i];
        }
        None
    }
}

fn warning(source: &Source<'_>, token: &Token<'_>, message: String) -> Value {
    json!({
        "source":"xrack","code":"retarget-map","severity":2,
        "range":source.range(token.range.start+1,token.range.end-1),
        "message":message
    })
}

fn check_mapping(
    tokens: &[Token<'_>],
    owner: usize,
    source: &Source<'_>,
    workspace: &Workspace<'_>,
) -> Option<Vec<Value>> {
    let rows = literal_scene_rows(tokens, owner, "mapping");
    if rows.is_empty() {
        return None;
    }
    let mut issues = Vec::new();
    let mut sides = Vec::new();
    for (label, url, asset, field) in [
        ("source", "source", "source-asset", "source-node"),
        ("target", "target", "target-asset", "target-node"),
    ] {
        let Some(rig) = animation_mesh_path(tokens, owner, url, asset)
            .and_then(|path| Rig::load(&path, workspace))
        else {
            continue;
        };
        let mut by_node = BTreeMap::new();
        let mut bindings = Vec::new();
        for (row, &open) in rows.iter().enumerate() {
            let Some(index) = literal_field_value(tokens, open, field) else {
                continue;
            };
            let Some([token, separator]) = tokens.get(index..index + 2) else {
                continue;
            };
            if !token.quoted() || !matches!(separator.text, "," | "}") {
                continue;
            }
            let Ok(name) = serde_json::from_str::<String>(token.text) else {
                continue;
            };
            let Some(node) = rig.resolve(&name) else {
                issues.push(warning(
                    source,
                    token,
                    format!("Unknown or ambiguous {label} joint `{name}`"),
                ));
                continue;
            };
            if let Some(previous) = by_node.insert(node, row) {
                issues.push(warning(
                    source,
                    token,
                    format!(
                        "The {label} joint `{name}` is already mapped in row {}",
                        previous + 1
                    ),
                ));
                continue;
            }
            bindings.push((node, token));
        }
        if bindings.len() == rows.len() {
            let ancestry = bindings
                .into_iter()
                .map(|(node, token)| (rig.mapped_parent(node, &by_node), token))
                .collect::<Vec<_>>();
            sides.push(ancestry);
        }
    }
    if let [from, to] = sides.as_slice() {
        for ((left, _), (right, token)) in from.iter().zip(to) {
            if left != right {
                issues.push(warning(
                    source,
                    token,
                    "The nearest mapped ancestors of these two joints belong to different rows"
                        .into(),
                ));
            }
        }
    }
    Some(issues)
}

impl Workspace<'_> {
    pub(crate) fn retarget_diagnostics(&self, text: &str, source: &Source<'_>) -> Vec<Value> {
        if !text.contains("AnimationRetarget3D") {
            return Vec::new();
        }
        let tokens = editor_tokens::scan(text);
        let code = tokens
            .iter()
            .filter(|token| token.code())
            .collect::<Vec<_>>();
        let index = Index::new(&code, text.len());
        let imports = self.import_targets(&tokens);
        let mut issues = Vec::new();
        for scope in &index.scopes {
            let Role::Element { kind, .. } = scope.role else {
                continue;
            };
            if imports
                .get(kind)
                .is_some_and(|target| target.name == "AnimationRetarget3D")
                && let Ok(owner) = tokens.binary_search_by_key(&scope.body, |token| token.range.end)
                && let Some(errors) = check_mapping(&tokens, owner, source, self)
            {
                issues.extend(errors);
            }
        }
        issues
    }
}
