//! Local editor metadata. Scene files, compiled actors and game saves never
//! receive canvas state or debugger settings.
use super::{Editor, Projection, invalid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use studio_ui::Studio;
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Watch {
    pub owner: String,
    pub path: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Marks {
    pub positions: BTreeMap<String, (i64, i64)>,
    pub stops: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, Rule>,
    pub watches: Vec<Watch>,
}
/// A debugger filter on captured values. Never evaluate user expressions here.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Rule {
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
pub(crate) type SceneMarks = BTreeMap<u32, Marks>;

// Use the enclosing entry, branch path and sibling occurrence of a named
// operation. Line numbers, whitespace and input expressions can change.
pub(super) fn anchors(doc: &Projection) -> Vec<String> {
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
impl Editor {
    pub(crate) fn scene_marks(&self, index: usize) -> Option<&SceneMarks> {
        self.prefs
            .blueprints
            .get(&self.levels.catalog.names()[index])
    }
    pub(super) fn edit_marks(
        &mut self,
        ui: &Studio,
        action: &str,
        key: usize,
        delta: [f64; 2],
    ) -> io::Result<&'static str> {
        let canvas = &self.panels.xr;
        let id = self.selected.ok_or_else(|| invalid("Select an object"))?;
        let doc = canvas
            .doc
            .as_ref()
            .ok_or_else(|| invalid("Check source first"))?;
        let mut prefs = self.prefs.clone();
        let scene = self.levels.catalog.names()[self.levels.index].clone();
        let objects = prefs.blueprints.entry(scene.clone()).or_default();
        let temporary = self.doc.current().objects.iter().all(|obj| obj.id != id);
        let mut transient = self
            .session
            .as_ref()
            .and_then(|s| s.transient_marks.get(&id))
            .cloned()
            .unwrap_or_default();
        let marks = if temporary {
            &mut transient
        } else {
            objects.entry(id).or_default()
        };
        let result = match action {
            "xr-watch" => {
                let entries = ui.get_xr_fields();
                let row = entries
                    .get(key)
                    .filter(|_| ui.get_xr_mode() == 0 && ui.get_xr_palette())
                    .ok_or_else(|| invalid("Select a component field"))?;
                let watch = Watch {
                    owner: row.owner.clone(),
                    path: row.path.clone(),
                };
                if let Some(i) = marks.watches.iter().position(|w| w == &watch) {
                    if marks
                        .rules
                        .values()
                        .any(|rule| rule.source == format!("{}.{}", watch.owner, watch.path))
                    {
                        return Err(invalid("Field used by a breakpoint, Clear condition first"));
                    }
                    marks.watches.remove(i);
                    "Watch removed"
                } else {
                    if marks.watches.len() >= 3 {
                        return Err(invalid(
                            "Watch up to three fields per object. Click ★ Cancelable",
                        ));
                    }
                    marks.watches.push(watch);
                    "Watching field, Final value recorded after the next call"
                }
            }
            "xr-layout" => {
                marks.positions.clear();
                "Automatic layout restored"
            }
            "xr-select" => {
                let n = doc.node(key)?;
                let (x, y) = canvas.position(key, n);
                if !delta.iter().all(|v| v.is_finite()) {
                    return Err(invalid("Invalid coordinates"));
                }
                let position = (
                    (x + delta[0].clamp(-9600., 9600.) as i64).clamp(4, 9400),
                    (y + delta[1].clamp(-9600., 9600.) as i64).clamp(4, 9450),
                );
                marks.positions.insert(doc.anchors[key].clone(), position);
                "Node layout updated"
            }
            "xr-clear-breaks" => {
                marks.stops.clear();
                marks.rules.clear();
                "Object breakpoints cleared"
            }
            "xr-rule-apply" | "xr-rule-reset" => {
                if !ui.get_xr_attached() {
                    return Err(invalid("Attach a blueprint first"));
                }
                let anchor = &doc.anchors[canvas.selected];
                if action == "xr-rule-reset" {
                    marks.rules.remove(anchor);
                    "Unconditional breakpoint restored"
                } else {
                    let source = ui.get_xr_rule_source().trim().to_owned();
                    if source.is_empty()
                        || source.len() > 128
                        || source.chars().any(char::is_whitespace)
                    {
                        return Err(invalid("Fill tick, Local name or watched component.Field"));
                    }
                    if source.contains('.')
                        && !marks
                            .watches
                            .iter()
                            .any(|w| format!("{}.{}", w.owner, w.path) == source)
                    {
                        return Err(invalid("Watch this field in Component API first"));
                    }
                    let comparison = u8::try_from(ui.get_xr_rule_op())
                        .ok()
                        .filter(|&n| n < 9)
                        .ok_or_else(|| invalid("Invalid comparison"))?;
                    let threshold = if comparison >= 6 {
                        0
                    } else {
                        ui.get_xr_rule_limit()
                            .trim()
                            .parse::<i32>()
                            .map_err(|_| invalid("Integer threshold required"))?
                    };
                    let every = ui
                        .get_xr_rule_every()
                        .trim()
                        .parse::<u32>()
                        .ok()
                        .filter(|n| (1..=1000000).contains(n))
                        .ok_or_else(|| invalid("Hit interval must be 1 to 1000000"))?;
                    marks.stops.insert(anchor.clone());
                    marks.rules.insert(
                        anchor.clone(),
                        Rule {
                            source,
                            comparison,
                            threshold,
                            every,
                        },
                    );
                    "Conditional breakpoint enabled, Count resets on play"
                }
            }
            "xr-break" => {
                if !ui.get_xr_attached() {
                    return Err(invalid("Attach a blueprint first"));
                }
                let anchor = &doc.anchors[canvas.selected];
                if marks.stops.remove(anchor) {
                    marks.rules.remove(anchor);
                    "Breakpoint removed"
                } else {
                    marks.stops.insert(anchor.clone());
                    "Breakpoint set, Pause at the end of the current tick on hit"
                }
            }
            _ => return Err(invalid("Unknown blueprint setting")),
        };
        if temporary {
            if let Some(s) = self.session.as_mut() {
                s.transient_marks.insert(id, transient);
            }
            return Ok(result);
        }
        if marks.positions.is_empty() && marks.stops.is_empty() && marks.watches.is_empty() {
            objects.remove(&id);
        }
        if objects.is_empty() {
            prefs.blueprints.remove(&scene);
        }
        if self.peer.is_some() {
            // Collaborative layouts are local to this editor session.
            self.prefs = prefs;
        } else {
            self.persist(prefs)?;
        }
        Ok(result)
    }
}
