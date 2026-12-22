//! Local editor metadata. Scene files, compiled actors and game saves never
//! receive canvas state or debugger settings.
use super::Projection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub owner: String,
    pub path: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Marks {
    pub positions: BTreeMap<String, (i64, i64)>,
    pub stops: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, Rule>,
    pub watches: Vec<Watch>,
}
/// A debugger filter on captured values. Never evaluate user expressions here.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub source: String,
    pub comparison: u8,
    pub threshold: i32,
    pub every: u32,
}
impl Rule {
    pub fn label(&self) -> String {
        if let Some(change) = self
            .comparison
            .checked_sub(6)
            .and_then(|i| ["Changed", "Increased", "Decreased"].get(i as usize))
        {
            return format!("{} {}   ·   per {} times", self.source, change, self.every);
        }
        let op = [">=", "<=", "=", "≠", ">", "<"]
            .get(self.comparison as usize)
            .copied()
            .unwrap_or("?");
        format!(
            "{} {op} {}   ·   per {} times",
            self.source, self.threshold, self.every
        )
    }
    pub fn test(&self, value: f64, previous: Option<f64>) -> bool {
        if !value.is_finite() || self.every == 0 {
            return false;
        }
        let n = f64::from(self.threshold);
        match self.comparison {
            0 => value >= n,
            1 => value <= n,
            2 => value == n,
            3 => value != n,
            4 => value > n,
            5 => value < n,
            6 => previous.is_some_and(|v| v != value),
            7 => previous.is_some_and(|v| v < value),
            8 => previous.is_some_and(|v| v > value),
            _ => false,
        }
    }
}
pub type SceneMarks = BTreeMap<u32, Marks>;

// Use the enclosing entry, branch path and sibling occurrence of a named
// operation. Line numbers, whitespace and input expressions can change.
pub fn anchors(doc: &Projection) -> Vec<String> {
    let mut counters = BTreeMap::<String, usize>::new();
    let mut paths = Vec::with_capacity(doc.nodes.len());
    let mut keys = Vec::with_capacity(doc.nodes.len());
    for n in &doc.nodes {
        let Some((parent, pin)) = n.parent else {
            let name = n.port.as_deref().unwrap_or("tick");
            paths.push(name.to_owned());
            keys.push(name.to_owned());
            continue;
        };
        let path = if pin == 0 {
            paths[parent].clone()
        } else {
            format!("{}/{pin}", keys[parent])
        };
        let name = if let Some(field) = &n.access {
            format!("field/{}/{}/{}", field.write, field.owner, field.path)
        } else if let Some(port) = &n.port {
            format!("call/{port}")
        } else if let Some(local) = n.outputs.first() {
            format!("let/{local}")
        } else if let Some(local) = &n.assignment {
            format!("assign/{local}")
        } else if n.branch() {
            "if".into()
        } else {
            doc.text[n.range.clone()]
                .split('(')
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .collect()
        };
        let prefix = format!("{path}/{name}");
        let index = counters.entry(prefix.clone()).or_default();
        keys.push(format!("{prefix}#{index}"));
        *index += 1;
        paths.push(path);
    }
    keys
}
