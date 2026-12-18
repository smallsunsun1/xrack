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
use crate::play;
use std::{collections::VecDeque, io, rc::Rc};
use studio_ui::{Entry, Studio, XrSample};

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
            .ok_or_else(|| invalid("尚无执行记录，请推进一帧"))?;
        let (mut i, mut step) = index(history, self.review.as_ref());
        let mut pick = false;
        match action {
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
                    .ok_or_else(|| invalid("请选择有效的监视字段"))?;
                let (label, _) = value
                    .split_once("  ")
                    .ok_or_else(|| invalid("监视字段不可用"))?;
                i = (0..i)
                    .rev()
                    .find(|&j| {
                        history[j].watches.iter().any(|old| {
                            old.split_once("  ")
                                .is_some_and(|(k, _)| k == label && old != value)
                        })
                    })
                    .ok_or_else(|| invalid("更早记录中没有不同的监视值"))?;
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
                    .ok_or_else(|| invalid("本次调用中没有可跳转的后续语句"))?;
            }
            "xr-goto" => step = key,
            "xr-step" => step = (step + 1) % history[i].keys.len(),
            "xr-prev" => step = step.checked_sub(1).unwrap_or(history[i].keys.len() - 1),
            _ => return Err(invalid("未知调试操作")),
        }
        let sample = history.get(i).ok_or_else(|| invalid("记录已过期"))?.clone();
        if pick {
            step = sample.hit.unwrap_or_else(|| sample.keys.len() - 1);
        }
        let node = *sample
            .keys
            .get(step)
            .ok_or_else(|| invalid("此语句不存在"))?;
        s.runtime.app.pause(true);
        self.choose(ui, node);
        self.review = Some((sample, step));
        Ok("正在回看真实执行记录，游戏世界停留在最新模拟帧")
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
            format!("{}   ·   已匹配 {hits}", r.label())
        }));
        ui.set_xr_hit(false);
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
            ui.set_xr_sample_name("等待执行".into());
            ui.set_xr_arguments(String::new());
            ui.set_xr_history_label("等待执行记录".into());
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
            ui.set_xr_inspection("断点会在命中语句所在的模拟帧结束时暂停。\n\n开启调试后可回看最近 120 次调用。局部变量取自语句执行前，调用结果取自本次执行。".into());
            ui.set_xr_inspection_height(164);
            return None;
        };
        let (i, step) = index(history, self.review.as_ref());
        let sample = &history[i];
        let trace = &sample.trace;
        ui.set_xr_watch_count(sample.watches.len() as i64);
        let previous = i.checked_sub(1).and_then(|i| history.get(i));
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
            "第 {} 帧    /    {name}    ·    {} / {}",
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
                                .map_or("函数", String::as_str)
                        )
                    },
                    chosen: step == idx,
                })
                .collect(),
        );
        ui.set_xr_sample_name(format!("第 {} 帧   /   {name}", sample.tick));
        ui.set_xr_arguments(if sample.args.is_empty() {
            "无参数".into()
        } else {
            sample.args.clone()
        });
        let stop = &trace.steps[step];
        let mut lines = vec![format!("L{}:{}   ·   语句执行前", stop.line, stop.column)];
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
            lines.push("暂无局部变量".into());
        }
        lines.push(format!("调用栈  ·  {} 层", stop.frames.len()));
        for (depth, frame) in stop.frames.iter().enumerate() {
            lines.push(format!("  #{depth}   {frame}"));
        }
        if !trace.fields.is_empty() {
            lines.push("本次调用".into());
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
