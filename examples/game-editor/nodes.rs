//! Editing works on a graph copy. The history receives exactly one checked
//! transaction on release, leaving the running world's cached plans intact.
use super::{Editor, invalid, play};
use std::io;
use studio_ui::{GraphCard, GraphEdge, Studio};
use xrack_ecs::Inspection;
use xrack_game::{
    animation::{Animator, Player, Pose},
    brain::{Brain, Condition, Decision, Task},
    graph::{DecisionGraph, Domain, Graph, Guard, MaterialGraph, MotionGraph, NodeKind, Wire},
    map::WorldMap,
};

#[derive(Default)]
pub(super) struct Selection {
    pub object: Option<u32>,
    pub node: u32,
    pub source: Option<u32>,
    pub wire: Option<usize>,
}
fn domain(mode: u8) -> Domain {
    if mode == 9 {
        return Domain::Material;
    }
    if mode == 6 {
        Domain::Motion
    } else {
        Domain::Behavior
    }
}
fn name(mode: u8) -> &'static str {
    if mode == 9 {
        return "MaterialGraph";
    }
    if mode == 6 {
        "MotionGraph"
    } else {
        "DecisionGraph"
    }
}
fn graph(map: &WorldMap, id: u32, mode: u8) -> (Graph, bool) {
    if mode == 9 {
        let material = play::read::<MaterialGraph>(map, id, "MaterialGraph");
        let present = material.is_some();
        return (material.unwrap_or_default().graph, present);
    }
    if mode == 6 {
        if let Some(g) = play::read::<MotionGraph>(map, id, "MotionGraph") {
            return (g.graph, true);
        }
        (
            Graph::from_animator(&play::read::<Animator>(map, id, "Animator").unwrap_or_default()),
            false,
        )
    } else {
        if let Some(g) = play::read::<DecisionGraph>(map, id, "DecisionGraph") {
            return (g.graph, true);
        }
        (
            Graph::from_rules(&play::read::<Brain>(map, id, "Brain").unwrap_or_default()),
            false,
        )
    }
}
fn inspect(graph: &Graph, mode: u8) -> Inspection {
    if mode == 9 {
        return Inspection::collect(&MaterialGraph {
            graph: graph.clone(),
        });
    }
    if mode == 6 {
        Inspection::collect(&MotionGraph {
            graph: graph.clone(),
        })
    } else {
        Inspection::collect(&DecisionGraph {
            graph: graph.clone(),
        })
    }
}
pub(super) fn validate(map: &WorldMap, id: u32, component: &str) -> io::Result<()> {
    if !map
        .scene
        .components(id)
        .is_some_and(|d| d.contains_key(component))
    {
        return Ok(());
    }
    match component {
        "MaterialGraph" => graph(map, id, 9)
            .0
            .validate(Domain::Material)
            .map_err(invalid),
        "DecisionGraph" => graph(map, id, 5)
            .0
            .validate(Domain::Behavior)
            .map_err(invalid),
        "MotionGraph" => graph(map, id, 6)
            .0
            .validate(Domain::Motion)
            .map_err(invalid),
        _ => Ok(()),
    }
}
pub(super) fn locked(name: &str, path: &str) -> bool {
    matches!(name, "MotionGraph" | "DecisionGraph" | "MaterialGraph")
        && (path == "graph.entry"
            || path.ends_with(".id")
            || path.ends_with(".len")
            || path.ends_with(".from")
            || path.ends_with(".to")
            || path.ends_with(".kind")
            || name != "MotionGraph" && path.contains("wires["))
}
fn caption(kind: &NodeKind) -> String {
    match kind {
        NodeKind::Select => "优先选择".into(),
        NodeKind::Sequence => "顺序执行".into(),
        NodeKind::Check(c) => super::panels::condition(*c),
        NodeKind::Act(t) => super::panels::task(*t).into(),
        NodeKind::Color([r, g, b]) => format!("#{r:02X}{g:02X}{b:02X}"),
        NodeKind::Mix(w) => format!("{w} / 255"),
        NodeKind::State { clip, .. } => clip.chars().take(12).collect(),
    }
}
fn guard_text(w: &Wire) -> String {
    match w.guard {
        Guard::Match => "匹配目标".into(),
        Guard::On(p) => format!("{p:?}"),
        Guard::After(t) => format!("{t} 帧后"),
    }
}
pub(super) fn draw(
    ui: &mut Studio,
    map: &WorldMap,
    id: u32,
    mode: u8,
    selection: &mut Selection,
    session: Option<&play::Session>,
) {
    let (g, attached) = graph(map, id, mode);
    if selection.object != Some(id) || g.node(selection.node).is_none() {
        *selection = Selection {
            object: Some(id),
            node: g.entry,
            ..Default::default()
        };
    }
    selection.wire = selection
        .wire
        .filter(|&i| g.wires.get(i).is_some_and(|w| w.from == selection.node));
    let current = session.and_then(|s| {
        let e = s.entity(id)?;
        if mode == 6 {
            Some(s.runtime.app.world.get::<Player>(e)?.node)
        } else {
            Some(s.runtime.app.world.get::<Decision>(e)?.active? as u32)
        }
    });
    let scope = if let Some(i) = selection.wire {
        format!("graph.wires[{i}].")
    } else if let Some(i) = g.nodes.iter().position(|n| n.id == selection.node) {
        format!("graph.nodes[{i}].")
    } else {
        String::new()
    };
    ui.set_graph_scope(scope);
    ui.set_graph_attached(attached);
    ui.set_link_from(i64::from(selection.source.unwrap_or(0)));
    ui.set_graph_nodes(
        g.nodes
            .iter()
            .map(|n| GraphCard {
                key: n.id.into(),
                x: n.x.into(),
                y: n.y.into(),
                title: caption(&n.kind),
                tag: format!(
                    "{}#{}  {}",
                    if n.id == g.entry { "★ " } else { "" },
                    n.id,
                    match n.kind {
                        NodeKind::Color(_) => "颜色",
                        NodeKind::Mix(_) => "混合",
                        NodeKind::Select | NodeKind::Sequence => "组合",
                        NodeKind::Check(_) => "条件",
                        NodeKind::Act(_) => "行动",
                        NodeKind::State { .. } => "状态",
                    }
                ),
                chosen: selection.node == n.id,
                running: attached && current == Some(n.id),
                output: !matches!(n.kind, NodeKind::Act(_) | NodeKind::Color(_)),
            })
            .collect(),
    );
    let mut paths = Vec::new();
    let mut rank = 0;
    for (i, w) in g.wires.iter().enumerate() {
        if mode == 6 && w.from != selection.node {
            continue;
        }
        let (Some(a), Some(b)) = (g.node(w.from), g.node(w.to)) else {
            continue;
        };
        let x = a.x as i32 + 111;
        let y = a.y as i32 + 25;
        let tx = b.x as i32;
        let ty = b.y as i32 + 25;
        let dx = ((tx - x).abs() / 2).clamp(28, 110);
        if w.from == selection.node {
            rank += 1;
        }
        let curve = if (tx < x && (y - ty).abs() < 44)
            || ((tx - x).abs() > 265 && (y - ty).abs() < 54)
        {
            let detour = if y < 100 { y + 72 } else { y - 72 };
            format!(
                "M{x} {y} C{} {y} {} {detour} {x} {detour} L{tx} {detour} C{} {detour} {} {ty} {tx} {ty}",
                x + 33,
                x + 33,
                tx - 28,
                tx - 28
            )
        } else {
            format!("M{x} {y} C{} {y} {} {ty} {tx} {ty}", x + dx, tx - dx)
        };
        paths.push(GraphEdge {
            index: i as i64,
            path: format!(
                "{curve} M{} {} L{tx} {ty} L{} {}",
                tx - 7,
                ty - 5,
                tx - 7,
                ty + 5
            ),
            chosen: selection.wire == Some(i),
            lit: w.from == selection.node,
            label: if w.from == selection.node {
                rank.to_string()
            } else {
                String::new()
            },
            x: i64::from(tx - 16),
            y: i64::from(ty - 19),
        });
    }
    let mut layers = [String::new(), String::new(), String::new()];
    for wire in &paths {
        let group = if wire.chosen {
            2
        } else if wire.lit {
            1
        } else {
            0
        };
        layers[group].push_str(&wire.path);
        layers[group].push(' ');
    }
    let [base, lit, active] = layers;
    ui.set_base_lines(base);
    ui.set_lit_lines(lit);
    ui.set_active_lines(active);
    ui.set_graph_edges(paths);
    ui.set_graph_info(if let Some(from) = selection.source {
        format!("从 #{from} 连线 · 点击终点节点，重复点击输出口取消")
    } else if let Some(w) = selection.wire.and_then(|i| g.wires.get(i)) {
        format!(
            "{} → {}     {}",
            w.from,
            w.to,
            if mode == 6 {
                format!("{} · 混合 {} 帧", guard_text(w), w.blend)
            } else {
                "按输出顺序求值".into()
            }
        )
    } else if !attached {
        "这是现有配置的预览 · 启用后由节点图控制".into()
    } else {
        format!(
            "#{}   ·   {} 个节点   ·   {} 条输出",
            selection.node,
            g.nodes.len(),
            rank
        )
    });
}
impl Editor {
    pub(super) fn graph_action(
        &mut self,
        action: &str,
        a: [f64; 2],
        b: [f64; 2],
    ) -> io::Result<&'static str> {
        let id = self.selected.ok_or_else(|| invalid("请选择对象"))?;
        if action == "graph-material" {
            self.panels.mode = 9;
            self.panels.graph = Default::default();
        }
        if action == "graph-open" {
            self.panels.mode = if self.panels.mode == 4 { 6 } else { 5 };
            self.panels.graph = Default::default();
        }
        let mode = self.panels.mode;
        if !matches!(mode, 5 | 6 | 9) {
            return Err(invalid("请打开节点图"));
        }
        self.inspector.select_component(name(mode))?;
        self.properties = true;
        self.catalog = false;
        let map = self
            .session
            .as_ref()
            .map_or(self.doc.current(), |s| &s.scene);
        let (mut g, attached) = graph(map, id, mode);
        let selection = &mut self.panels.graph;
        let start = if selection.object == Some(id) && g.node(selection.node).is_some() {
            selection.node
        } else {
            g.entry
        };
        let mut selected = start;
        let mut wire = selection.wire;
        let mut changed = false;
        let key = a[0] as u32;
        let readonly = self.session.is_some();
        let mut link = selection.source;
        match action {
            "graph-open" | "graph-material" => {
                selected = g.entry;
                wire = None;
                link = None;
            }
            "graph-enable" if !readonly => {
                changed = true;
            }
            "graph-output" if !readonly && attached => {
                if g.node(key).is_none() {
                    return Err(invalid("起点无效"));
                }
                link = if link == Some(key) { None } else { Some(key) };
                selected = key;
                wire = None;
            }
            "graph-node" => {
                if g.node(key).is_none() {
                    return Err(invalid("节点无效"));
                }
                selected = key;
                wire = None;
                if let Some(from) = link.take().filter(|_| !readonly) {
                    g.connect(
                        domain(mode),
                        Wire {
                            from,
                            to: key,
                            blend: 5,
                            ..Default::default()
                        },
                    )
                    .map_err(invalid)?;
                    selected = from;
                    wire = Some(g.wires.len() - 1);
                    changed = true;
                } else if !readonly && attached && b[0].hypot(b[1]) >= 3. {
                    let n = g
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == key)
                        .ok_or_else(|| invalid("节点无效"))?;
                    n.x = (f64::from(n.x) + b[0]).round().clamp(0., 3980.) as u32;
                    n.y = (f64::from(n.y) + b[1]).round().clamp(0., 4040.) as u32;
                    changed = true;
                }
            }
            "graph-wire" => {
                let ids: Vec<_> = g
                    .wires
                    .iter()
                    .enumerate()
                    .filter_map(|(i, w)| (w.from == start).then_some(i))
                    .collect();
                if ids.is_empty() {
                    return Err(invalid("当前节点没有输出连线"));
                }
                wire = Some(
                    ids[wire
                        .and_then(|i| ids.iter().position(|j| *j == i))
                        .map_or(0, |x| (x + 1) % ids.len())],
                );
                link = None;
            }
            "graph-edge" if attached => {
                let index = key as usize;
                selected = g
                    .wires
                    .get(index)
                    .ok_or_else(|| invalid("连线不存在"))?
                    .from;
                wire = Some(index);
                link = None;
            }
            "graph-layout" if !readonly && attached => {
                g.arrange();
                changed = true;
                link = None;
            }
            "graph-new" | "graph-clone" if !readonly && attached => {
                let kind = if mode == 9 {
                    if key == 0 {
                        NodeKind::Color([255, 255, 255])
                    } else {
                        NodeKind::Mix(128)
                    }
                } else if mode == 6 {
                    NodeKind::State {
                        pose: Pose::Idle,
                        clip: "Idle".into(),
                        repeat: true,
                    }
                } else {
                    match key {
                        0 => NodeKind::Select,
                        1 => NodeKind::Sequence,
                        2 => NodeKind::Check(Condition::Always),
                        _ => NodeKind::Act(Task::Wait),
                    }
                };
                let kind = if action == "graph-clone" {
                    g.node(start)
                        .ok_or_else(|| invalid("没有选中的节点"))?
                        .kind
                        .clone()
                } else {
                    kind
                };
                let (x, y) = (0..240)
                    .map(|i| (8 + (i % 5) * 141, 10 + (i / 5) * 84))
                    .find(|&(x, y)| {
                        !g.nodes
                            .iter()
                            .any(|n| n.x.abs_diff(x) < 115 && n.y.abs_diff(y) < 52)
                    })
                    .ok_or_else(|| invalid("请先整理节点"))?;
                selected = g.add(kind, x, y).map_err(invalid)?;
                wire = None;
                link = None;
                changed = true;
            }
            "graph-entry" if !readonly && attached => {
                g.entry = start;
                changed = true;
                link = None;
            }
            "graph-delete" if !readonly && attached => {
                g.remove(start).map_err(invalid)?;
                selected = g.entry;
                wire = None;
                link = None;
                changed = true;
            }
            "graph-unlink" | "graph-promote" if !readonly && attached => {
                let i = wire
                    .filter(|i| g.wires.get(*i).is_some_and(|w| w.from == start))
                    .ok_or_else(|| invalid("先点击切换连线"))?;
                if action == "graph-unlink" {
                    g.wires.remove(i);
                    wire = None;
                } else {
                    let j = (0..i)
                        .rev()
                        .find(|&j| g.wires[j].from == start)
                        .ok_or_else(|| invalid("已是首条连线"))?;
                    g.wires.swap(i, j);
                    wire = Some(j);
                }
                changed = true;
                link = None;
            }
            _ => return Err(invalid("请先启用节点图，停止试玩后编辑")),
        }
        let data = inspect(&g, mode);
        let prefix = if let Some(i) = wire {
            format!("graph.wires[{i}].guard")
        } else {
            let i = g
                .nodes
                .iter()
                .position(|n| n.id == selected)
                .ok_or_else(|| invalid("节点无效"))?;
            format!("graph.nodes[{i}].kind")
        };
        let field_index = if wire.is_none() {
            let child = format!("{prefix}.");
            data.iter()
                .position(|(k, _, _)| k.starts_with(&child))
                .or_else(|| data.iter().position(|(k, _, _)| k == prefix))
        } else {
            data.iter().position(|(k, _, _)| k == prefix)
        }
        .unwrap_or(0);
        if changed {
            g.validate(domain(mode)).map_err(invalid)?;
            let registry = self.inspector.registry();
            self.doc.edit(|map| {
                let mut fields = map.scene.components(id).cloned().unwrap_or_default();
                registry
                    .attach_data(&mut fields, name(mode))
                    .map_err(io::Error::other)?;
                fields.insert(name(mode).into(), data.stored);
                map.set_components(id, fields)
            })?;
        }
        *selection = Selection {
            object: Some(id),
            node: selected,
            wire,
            source: link,
        };
        self.inspector.select_page(field_index / 3);
        Ok("已更新节点图")
    }
}
