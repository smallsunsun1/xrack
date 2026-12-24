use super::{Editor, invalid};
pub(crate) use crate::logic::marks::*;
use crate::studio_ui::Studio;
use std::io;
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
                    if let Some(name) = source.strip_prefix("signal.") {
                        doc.validate_signal(name)?;
                    }
                    if source.contains('.')
                        && !source.starts_with("signal.")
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
