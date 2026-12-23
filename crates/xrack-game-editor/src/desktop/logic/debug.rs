//! Game editor integration for frame-boundary breakpoints. Navigation only
//! selects immutable snapshots and never steps, restores or mutates the world.
use super::{
    Canvas, Editor, Marks, Projection,
    host::{
        Trace,
        live::{Hit, Sample},
    },
    invalid,
};
use crate::desktop::play;
use crate::studio_ui::{Entry, Studio, XrSample};
use std::{collections::VecDeque, io, rc::Rc};

pub(super) type Review = (Rc<Sample>, usize);

fn label(doc: &Projection, key: usize, marked: bool) -> String {
    let n = &doc.nodes[key];
    format!(
        "{} L{}  ·  {}",
        if marked { "●" } else { " " },
        n.span.line,
        n.label.chars().take(19).collect::<String>()
    )
}
fn index(history: &VecDeque<Rc<Sample>>, review: Option<&Review>) -> (usize, usize) {
    if let Some((sample, step)) = review
        && let Some(i) = history.iter().rposition(|s| Rc::ptr_eq(s, sample))
    {
        return (i, *step);
    }
    let latest = history.len() - 1;
    let sample = &history[latest];
    (latest, sample.hit.unwrap_or_else(|| sample.keys.len() - 1))
}

impl Canvas {
    pub(crate) fn clear_trace(&mut self) {
        self.review = None;
        self.baseline = None;
        self.trace = None;
        self.cursor = None;
    }

    fn pause_at(&mut self, ui: &mut Studio, scene: &xrack_game::map::WorldMap, hit: Hit) {
        if let Some(source) = play::read::<super::ActorSource>(scene, hit.actor, super::NAME) {
            if self.actor != Some(hit.actor)
                || self.doc.as_ref().is_none_or(|d| d.text != source.source)
            {
                self.load(ui, hit.actor, &source.source, hit.key);
            }
            self.follow = true;
            self.choose(ui, hit.key);
            self.review = Some((hit.sample.clone(), hit.sample.hit.unwrap_or_default()));
        }
        ui.set_xr_debug(true);
        ui.set_xr_palette(false);
    }
    pub(super) fn inspect_history(
        &mut self,
        ui: &mut Studio,
        s: &mut play::Session,
        id: u32,
        action: &str,
        key: usize,
    ) -> io::Result<&'static str> {
        let history = s
            .actors
            .monitor
            .history(id)
            .filter(|h| !h.is_empty())
            .ok_or_else(|| invalid("No execution history, Advance one frame"))?;
        let (mut i, mut step) = index(history, self.review.as_ref());
        let mut pick = false;
        match action {
            "xr-pin-sample" => {
                if self.baseline.take().is_some() {
                    return Ok("Baseline cleared");
                }
                self.baseline = Some((history[i].clone(), step));
            }
            "xr-previous-hit" | "xr-next-hit" => {
                let after = action == "xr-next-hit";
                let mut hits = history
                    .iter()
                    .enumerate()
                    .flat_map(|(row, s)| {
                        s.keys
                            .iter()
                            .enumerate()
                            .map(move |(at, k)| ((row, at), *k))
                    })
                    .filter(|(_, node)| *node == self.selected);
                (i, step) = if after {
                    hits.find(|(pos, _)| *pos > (i, step))
                } else {
                    hits.rfind(|(pos, _)| *pos < (i, step))
                }
                .map(|(pos, _)| pos)
                .ok_or_else(|| invalid("No execution of this node in that direction"))?;
            }
            "xr-older" => {
                i = i.saturating_sub(1);
                pick = true
            }
            "xr-newer" => {
                i = (i + 1).min(history.len() - 1);
                pick = true
            }
            "xr-latest" => {
                i = history.len() - 1;
                pick = true
            }
            "xr-history" => {
                i = key;
                pick = true
            }
            "xr-watch-back" => {
                let value = history[i]
                    .watches
                    .get(key)
                    .ok_or_else(|| invalid("Select a valid watch"))?;
                let (label, _) = value
                    .split_once("  ")
                    .ok_or_else(|| invalid("Watch unavailable"))?;
                i = (0..i)
                    .rev()
                    .find(|&j| {
                        history[j].watches.iter().any(|old| {
                            old.split_once("  ")
                                .is_some_and(|(k, _)| k == label && old != value)
                        })
                    })
                    .ok_or_else(|| invalid("No earlier record has another watch value"))?;
                pick = true;
            }
            "xr-over" | "xr-out" => {
                let steps = &history[i].trace.steps;
                let depth = steps[step].frames.len();
                step = (step + 1..steps.len())
                    .find(|&s| {
                        if action == "xr-over" {
                            steps[s].frames.len() <= depth
                        } else {
                            steps[s].frames.len() < depth
                        }
                    })
                    .ok_or_else(|| invalid("No later statement to jump to in this call"))?;
            }
            "xr-goto" => step = key,
            "xr-step" => step = (step + 1) % history[i].keys.len(),
            "xr-prev" => step = step.checked_sub(1).unwrap_or(history[i].keys.len() - 1),
            _ => return Err(invalid("Unknown debug action")),
        }
        let sample = history
            .get(i)
            .ok_or_else(|| invalid("Record expired"))?
            .clone();
        if pick {
            step = sample.hit.unwrap_or_else(|| sample.keys.len() - 1);
        }
        let node = *sample
            .keys
            .get(step)
            .ok_or_else(|| invalid("Statement not found"))?;
        s.pause(true);
        self.choose(ui, node);
        self.review = Some((sample, step));
        Ok("Reviewing recorded calls. The simulation remains paused.")
    }

    pub(super) fn draw_debug<'a>(
        &self,
        ui: &mut Studio,
        doc: &Projection,
        id: u32,
        marks: Option<&Marks>,
        session: Option<&'a play::Session>,
    ) -> Option<(&'a Trace, usize)> {
        let marked = |k: usize| marks.is_some_and(|m| m.stops.contains(&doc.anchors[k]));
        let breaks: Vec<_> = (0..doc.nodes.len()).filter(|&i| marked(i)).collect();
        ui.set_xr_break_count(breaks.len() as i64);
        ui.set_xr_marked(marked(self.selected));
        let rule = marks.and_then(|m| m.rules.get(&doc.anchors[self.selected]));
        ui.set_xr_rule_summary(rule.map_or_else(String::new, |r| {
            let hits = session.map_or(0, |s| s.actors.monitor.matched(id, self.selected));
            format!("{}   ·   Matches {hits}", r.label())
        }));
        ui.set_xr_hit(false);
        ui.set_xr_baseline(self.baseline.is_some());
        ui.set_xr_watch_count(0);
        if !ui.get_xr_debug() {
            if !ui.get_xr_history().is_empty() {
                ui.set_xr_history(vec![]);
            }
            if !ui.get_xr_watches().is_empty() {
                ui.set_xr_watches(vec![]);
            }
            return None;
        }
        let history = session
            .and_then(|s| s.actors.monitor.history(id))
            .filter(|h| !h.is_empty());
        let Some(history) = history else {
            ui.set_xr_history(vec![]);
            ui.set_xr_watches(vec![]);
            ui.set_xr_sample_name("Pending".into());
            ui.set_xr_arguments(String::new());
            ui.set_xr_history_label("Waiting for execution".into());
            ui.set_xr_stack_offset(0);
            ui.set_xr_stack_height(if session.is_some() {
                0
            } else {
                (breaks.len() * 31) as i64
            });
            ui.set_xr_stack(if session.is_some() {
                vec![]
            } else {
                breaks
                    .iter()
                    .enumerate()
                    .map(|(i, &k)| Entry {
                        slot: i as i64,
                        key: k as i64,
                        label: label(doc, k, true),
                        chosen: k == self.selected,
                    })
                    .collect()
            });
            ui.set_xr_inspection("Breakpoints pause at the end of the simulation tick.\n\nReview the last 120 calls, the locals before each statement and the results of each call.".into());
            ui.set_xr_inspection_height(164);
            return None;
        };
        let (i, step) = index(history, self.review.as_ref());
        let sample = &history[i];
        let trace = &sample.trace;
        ui.set_xr_watch_count(sample.watches.len() as i64);
        let previous = self
            .baseline
            .as_ref()
            .map(|(s, _)| s)
            .or_else(|| i.checked_sub(1).and_then(|i| history.get(i)));
        ui.set_xr_watches(
            sample
                .watches
                .iter()
                .enumerate()
                .map(|(i, value)| Entry {
                    key: i as i64,
                    slot: i as i64,
                    label: value.clone(),
                    chosen: previous.is_some_and(|p| {
                        p.watches.get(i).is_some_and(|old| {
                            old != value
                                && old.split_once("  ").map(|v| v.0)
                                    == value.split_once("  ").map(|v| v.0)
                        })
                    }),
                })
                .collect(),
        );
        ui.set_xr_hit(sample.hit.is_some());
        let name = trace.entry.as_deref().unwrap_or("tick");
        ui.set_xr_history_label(format!(
            "Frame {}    /    {name}    ·    {} / {}",
            sample.tick,
            i + 1,
            history.len()
        ));
        ui.set_xr_history(
            history
                .iter()
                .enumerate()
                .map(|(k, s)| XrSample {
                    index: k as i64,
                    frame: s.tick as i64,
                    hit: s.hit.is_some(),
                    event: s.trace.entry.is_some(),
                    active: i == k,
                    name: s.trace.entry.clone().unwrap_or_else(|| "tick".into()),
                })
                .collect(),
        );
        ui.set_xr_stack_offset((step * 31) as i64);
        ui.set_xr_stack_height((trace.steps.len() * 31) as i64);
        ui.set_xr_stack(
            sample
                .keys
                .iter()
                .enumerate()
                .map(|(idx, &key)| Entry {
                    key: key as i64,
                    slot: idx as i64,
                    label: if trace.steps[idx].matches(&doc.nodes[key]) {
                        label(doc, key, marked(key))
                    } else {
                        format!(
                            "  ↳ {}",
                            trace.steps[idx]
                                .frames
                                .first()
                                .map_or("Function", String::as_str)
                        )
                    },
                    chosen: step == idx,
                })
                .collect(),
        );
        ui.set_xr_sample_name(format!("Frame {}   /   {name}", sample.tick));
        ui.set_xr_arguments(if sample.args.is_empty() {
            "No arguments".into()
        } else {
            sample.args.clone()
        });
        let stop = &trace.steps[step];
        let mut lines = vec![format!(
            "L{}:{}   ·   Before statement",
            stop.line, stop.column
        )];
        let hits = history
            .iter()
            .flat_map(|sample| &sample.keys)
            .filter(|&&k| k == self.selected)
            .count();
        lines.push(format!("Last {} calls  ·  Node hits {hits}", history.len()));
        if let Some((base, idx)) = &self.baseline {
            let old = &base.trace.steps[*idx];
            lines.push(format!("Baseline: frame {}  ·  L{}", base.tick, old.line));
            let values = |s: &Sample, at: usize| {
                let mut fields = std::collections::BTreeMap::new();
                for row in &s.watches {
                    if let Some((k, v)) = row.split_once("  ") {
                        fields.insert(k.to_owned(), v.to_owned());
                    }
                }
                for (k, v) in &s.trace.steps[at].locals {
                    fields.insert(format!("Local {k}"), v.clone());
                }
                fields
            };
            let a = values(base, *idx);
            let b = values(sample, step);
            let before = lines.len();
            for name in a
                .keys()
                .chain(b.keys())
                .collect::<std::collections::BTreeSet<_>>()
            {
                if a.get(name) != b.get(name) {
                    lines.push(format!(
                        "{}  {} → {}",
                        name,
                        a.get(name).map_or("—", String::as_str),
                        b.get(name).map_or("—", String::as_str)
                    ));
                }
            }
            if lines.len() == before {
                lines.push("Watches and locals unchanged".into());
            }
        }
        let node = &doc.nodes[sample.keys[step]];
        if !stop.matches(node) {
            if let Some(line) = doc.text.lines().nth(stop.line.saturating_sub(1)) {
                lines.push(line.trim().chars().take(140).collect());
            }
        } else if node.parent.is_some() {
            let line = doc.text[node.range.clone()]
                .lines()
                .next()
                .unwrap_or_default();
            lines.push(line.chars().take(140).collect());
        }
        for (key, value) in &stop.locals {
            lines.push(format!("{key} = {value}"))
        }
        if stop.locals.is_empty() {
            lines.push("No locals".into());
        }
        lines.push(format!("Call stack  ·  {} Layer", stop.frames.len()));
        for (depth, frame) in stop.frames.iter().enumerate() {
            lines.push(format!("  #{depth}   {frame}"));
        }
        for (index, (name, args)) in trace.emissions.iter().enumerate() {
            lines.push(format!("{}   →   {}({})", index + 1, name, args.join(", ")));
        }
        if trace.omitted > 0 {
            lines.push(format!("… +{}", trace.omitted));
        }
        if !trace.fields.is_empty() {
            lines.push("Current call".into());
            lines.extend(trace.fields.iter().cloned());
        }
        if let Some((yaw, scale)) = trace.output.pose {
            lines.push(format!("pose({yaw}, {scale})"));
        }
        if let Some((pitch, roll)) = trace.output.tilt {
            lines.push(format!("tilt({pitch}, {roll})"));
        }
        if let Some([x, z]) = trace.output.drive {
            lines.push(format!("drive({x}, {z})"));
        }
        let height = lines
            .iter()
            .map(|s| s.chars().count().div_ceil(25).max(1) * 22)
            .sum::<usize>();
        ui.set_xr_inspection_height(height.max(140) as i64);
        ui.set_xr_inspection(lines.join("\n"));
        Some((trace, step))
    }
}
impl Editor {
    pub(crate) fn show_breakpoint(&mut self, ui: &mut Studio) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        let Some(hit) = session.actors.monitor.hit.take() else {
            return false;
        };
        self.selected = Some(hit.actor);
        self.selected_set.clear();
        self.multiple = false;
        self.panels.mode = 10;
        self.panels.xr.pause_at(ui, &session.scene, hit);
        true
    }
    pub(super) fn monitor_actor(&mut self, ui: &mut Studio, enabled: bool) -> io::Result<()> {
        let mut plan = self.debug_plan();
        plan.focus = if enabled { self.selected } else { None };
        if let Some(s) = self.session.as_mut() {
            plan.temporary(&s.transient_marks);
            s.actors
                .monitor
                .configure(plan, &s.scene, self.inspector.registry())?;
        }
        self.panels.xr.follow = enabled;
        self.panels.xr.review = None;
        if enabled {
            self.panels.xr.trace = None;
            self.panels.xr.cursor = None;
        }
        ui.set_xr_debug(enabled);
        ui.set_xr_palette(false);
        Ok(())
    }
}
