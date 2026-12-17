use super::{Editor, Node, Op, PANEL, Script, read, title};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};
use studio_ui::{Entry, FlowCard, Studio};
use xrack_runtime::Color;

fn name(g: &Script, index: u32) -> &str {
    g.variables
        .get(index as usize)
        .map_or("?", |v| v.name.as_str())
}
fn caption(g: &Script, op: &Op) -> String {
    match op {
        Op::Start => "第一帧".into(),
        Op::Every(n) => format!("每 {n} 帧"),
        Op::Cast => "成功施放".into(),
        Op::Hit => "伤害命中".into(),
        Op::Manual => "点击触发".into(),
        Op::Set { var, value } => format!("{} = {value}", name(g, *var)),
        Op::Add { var, value } => format!("{} += {value}", name(g, *var)),
        Op::Multiply { var, value } => format!("{} × {value}", name(g, *var)),
        Op::IfLess { var, limit } => format!("{} < {limit}", name(g, *var)),
        Op::Function(s) => s.clone(),
        Op::Call(id) => function_name(g, *id),
        Op::Return => "返回调用处".into(),
        Op::Wait(n) => format!("{n} 帧"),
        Op::Read { field, .. } | Op::Write { field, .. } => field.clone(),
        Op::Trace { var, .. } => name(g, *var).to_owned(),
    }
}
fn function_name(g: &Script, id: u32) -> String {
    if let Some(Node {
        op: Op::Function(s),
        ..
    }) = g.node(id)
    {
        s.clone()
    } else {
        format!("#{id}")
    }
}
fn editor(op: &Op) -> (&'static str, String) {
    match op {
        Op::Every(n) | Op::Wait(n) => ("帧数", n.to_string()),
        Op::Set { value, .. } | Op::Add { value, .. } | Op::Multiply { value, .. } => {
            ("数值", value.to_string())
        }
        Op::IfLess { limit, .. } => ("小于", limit.to_string()),
        Op::Function(s) => ("名称", s.clone()),
        Op::Trace { label, .. } => ("标签", label.clone()),
        _ => ("", String::new()),
    }
}
fn tone(op: &Op) -> u32 {
    match op {
        Op::IfLess { .. } => 0xd8a25aff,
        Op::Call(_) | Op::Function(_) | Op::Return => 0xb49afaff,
        Op::Write { .. } | Op::Read { .. } => 0x59cbbeff,
        Op::Trace { .. } | Op::Wait(_) => 0x89a7c3ff,
        _ if op.event() => 0xff858cff,
        _ => 0x75b3ffff,
    }
}

pub(super) fn arrange(g: &mut Script) {
    // Longest incoming execution chain defines a column. Function calls
    // are references, not control edges into a second copy of the body.
    let mut depth = BTreeMap::new();
    for _ in 0..g.nodes.len() {
        let mut changed = false;
        for n in &g.nodes {
            let next = depth.get(&n.id).copied().unwrap_or(0) + 1;
            for dst in [n.next, n.otherwise].into_iter().filter(|v| *v != 0) {
                let entry = depth.entry(dst).or_insert(0);
                if *entry < next {
                    *entry = next;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut used = BTreeSet::new();
    for n in &mut g.nodes {
        let d = depth.get(&n.id).copied().unwrap_or(0u32);
        let col = d % 22;
        let mut row = d / 22;
        while !used.insert((col, row)) {
            row += 1;
        }
        n.x = 14 + col * 174;
        n.y = 18 + row * 84;
    }
}

fn wire(path: &mut String, a: &Node, b: &Node, slot: usize) {
    let x = a.x as i32 + 133;
    let y = a.y as i32
        + if a.op.ports() == 2 {
            if slot == 0 { 23 } else { 49 }
        } else {
            35
        };
    let u = b.x as i32;
    let v = b.y as i32 + 35;
    let distance = ((u - x).abs() / 2).clamp(22, 92);
    if u <= x && a.x == b.x && a.y.abs_diff(b.y) >= 86 {
        let h = (a.y.min(b.y) + 34 + a.y.abs_diff(b.y) / 2) as i32;
        let _ = write!(
            path,
            "M{x} {y} C{} {y} {} {h} {x} {h} L{u} {h} C{} {h} {} {v} {u} {v} ",
            x + 23,
            x + 23,
            u - 20,
            u - 20
        );
    } else if u <= x && (y - v).abs() < 80 {
        let h = if y > 98 { y - 74 } else { y + 77 };
        let _ = write!(
            path,
            "M{x} {y} C{} {y} {} {h} {x} {h} L{u} {h} C{} {h} {} {v} {u} {v} ",
            x + 27,
            x + 27,
            u - 25,
            u - 25
        );
    } else {
        let _ = write!(
            path,
            "M{x} {y} C{} {y} {} {v} {u} {v} ",
            x + distance,
            u - distance
        );
    }
    let _ = write!(path, "M{} {} L{u} {v} L{} {} ", u - 7, v - 5, u - 7, v + 5);
}

impl Editor {
    pub(crate) fn draw_script(&mut self, ui: &mut Studio) {
        let run = self.session.as_ref();
        let stop = run.and_then(|r| r.scripts.stopped);
        ui.set_script_halted(stop.is_some());
        ui.set_script_owner(stop.map_or(0, |s| i64::from(s.actor)));
        if self.panels.mode != PANEL {
            return;
        }
        let id = self.selected.unwrap_or(0);
        let map = run.map_or(self.doc.current(), |s| &s.scene);
        let source = read(map, id);
        let Some(g) = source.as_ref().ok().and_then(Option::as_ref) else {
            ui.set_script_attached(false);
            ui.set_script_nodes(vec![]);
            ui.set_script_vars(vec![]);
            ui.set_script_status(
                source
                    .err()
                    .map_or_else(|| "选择一个对象，添加事件脚本".into(), |e| e.to_string()),
            );
            return;
        };
        let owner = (self.levels.index, id);
        self.flow.select(owner, g);
        let Some(selected) = g.node(self.flow.node) else {
            return;
        };
        let Some(var) = g.variables.get(self.flow.variable) else {
            return;
        };
        let breaks = self.flow.breaks.get(&owner);
        let marked = |node| breaks.is_some_and(|set| set.contains(&node));
        let state = run.and_then(|r| r.scripts.state(&r.runtime.app.world, id));
        let last = run.and_then(|r| r.scripts.last.get(&id).copied());
        let cursor = stop.filter(|s| s.actor == id).map(|s| s.node);
        let current = cursor.or(last);
        let mut paths: [String; 4] = Default::default();
        let mut cards = Vec::new();
        for n in &g.nodes {
            for (slot, dst) in [n.next, n.otherwise].into_iter().enumerate() {
                if let Some(b) = g.node(dst) {
                    let group = if current == Some(dst) && last == Some(n.id) {
                        3
                    } else if n.op.ports() == 2 {
                        slot + 1
                    } else {
                        0
                    };
                    wire(&mut paths[group], n, b, slot);
                }
            }
            cards.push(FlowCard {
                key: n.id.into(),
                x: n.x.into(),
                y: n.y.into(),
                label: title(&n.op).into(),
                detail: caption(g, &n.op),
                tone: Color(tone(&n.op)),
                chosen: n.id == selected.id,
                marked: marked(n.id),
                active: current == Some(n.id),
                entry: n.op.event() || matches!(n.op, Op::Function(_)),
                ports: n.op.ports() as i64,
                link: self
                    .flow
                    .link
                    .filter(|(key, _)| *key == n.id)
                    .map_or(-1, |(_, slot)| slot as i64),
            });
        }
        let [base, yes, no, lit] = paths;
        ui.set_script_edges(base);
        ui.set_script_true(yes);
        ui.set_script_false(no);
        ui.set_script_lit(lit);
        ui.set_script_attached(true);
        if ui.get_script_nodes() != cards {
            ui.set_script_nodes(cards);
        }
        ui.set_script_node(selected.id.into());
        ui.set_script_x(selected.x.into());
        ui.set_script_y(selected.y.into());
        ui.set_script_call(matches!(selected.op, Op::Call(_)));
        ui.set_script_marked(marked(selected.id));
        ui.set_script_cursor(cursor.map_or(0, i64::from));
        ui.set_script_tick(run.map_or(0, |r| r.runtime.app.time().tick as i64));
        ui.set_script_break_count(breaks.map_or(0, |v| {
            v.iter().filter(|&&id| g.node(id).is_some()).count() as i64
        }));
        ui.set_script_manual(g.nodes.iter().any(|n| matches!(n.op, Op::Manual)));
        ui.set_script_selected(format!("#{}    {}", selected.id, title(&selected.op)));
        ui.set_script_ports(selected.op.ports() as i64);
        ui.set_script_binding(
            selected
                .op
                .variable()
                .map_or_else(String::new, |i| name(g, i).into()),
        );
        ui.set_script_target(match &selected.op {
            Op::Read { field, .. } | Op::Write { field, .. } => field.clone(),
            Op::Call(id) => function_name(g, *id),
            _ => String::new(),
        });
        let (label, text) = editor(&selected.op);
        ui.set_script_value_label(label.into());
        ui.set_script_value(text);
        ui.set_script_name(var.name.clone());
        ui.set_script_initial(var.initial.to_string());
        ui.set_script_watch(
            state
                .and_then(|s| s.values().get(self.flow.variable))
                .map_or_else(String::new, i32::to_string),
        );
        ui.set_script_vars(
            g.variables
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let value = state
                        .and_then(|s| s.values().get(i))
                        .copied()
                        .unwrap_or(v.initial);
                    Entry {
                        key: i as i64,
                        slot: i as i64,
                        label: format!("{}    =    {value}", v.name),
                        chosen: self.flow.variable == i,
                    }
                })
                .collect(),
        );
        let mut stack = Vec::new();
        if let Some(s) = state {
            for &site in s.calls().iter().rev() {
                if let Some(Node {
                    op: Op::Call(target),
                    ..
                }) = g.node(site)
                {
                    stack.push(format!("{}  ←  #{site}", function_name(g, *target)));
                }
            }
            for (entry, wait) in s.waiting() {
                stack.push(format!("事件 #{entry}   等待 {wait} 帧"));
            }
        }
        ui.set_script_stack(if stack.is_empty() {
            "无活动函数".into()
        } else {
            stack.join("\n")
        });
        ui.set_script_history(run.map_or_else(String::new, |r| {
            r.scripts
                .trace
                .iter()
                .filter(|(actor, _)| *actor == id)
                .take(24)
                .map(|(_, s)| s.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        }));
        ui.set_script_status(if let Some(node) = cursor {
            format!("已暂停   ·   下一节点  #{node}")
        } else if let Some((node, slot)) = self.flow.link {
            format!("从 #{node} 输出 {} 连线，选择目标节点", slot + 1)
        } else if run.is_some() {
            format!(
                "第 {} 帧   ·   {}",
                ui.get_script_tick(),
                last.map_or_else(|| "等待事件".into(), |n| format!("上次执行 #{n}"))
            )
        } else {
            format!(
                "{} 个节点   ·   {} 个变量   ·   {} 个断点",
                g.nodes.len(),
                g.variables.len(),
                ui.get_script_break_count()
            )
        });
    }
}
