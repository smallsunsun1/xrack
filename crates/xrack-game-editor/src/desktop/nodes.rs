//! Editing works on a graph copy. The history receives exactly one checked
//! transaction on release, leaving the running world's cached plans intact.
use super::{Editor, invalid, play};
use crate::studio_ui::{GraphCard, GraphEdge, MotionProbe, Studio};
use std::io;
use xrack_ecs::Inspection;
use xrack_game::{
    animation::{Animator, Player, Pose},
    brain::{Brain, Condition, Decision, Task},
    graph::{
        AdvanceMode, DecisionGraph, Domain, Graph, Guard, MaterialGraph, MotionGraph, NodeKind,
        Wire,
    },
    map::WorldMap,
};

#[derive(Default)]
pub(super) struct Selection {
    pub object: Option<u32>,
    pub node: u32,
    pub source: Option<u32>,
    pub wire: Option<usize>,
    pub(super) probe: Option<(Pose, u32)>,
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
        let material = super::materials::effective(map, id).ok().flatten();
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
    if matches!(component, "MaterialGraph" | "MaterialInstance") {
        super::materials::validate(map)?;
    }
    match component {
        super::workbench::effects::NAME => super::workbench::effects::validate(map),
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
pub(super) use crate::nodes::locked;
fn caption(kind: &NodeKind) -> String {
    match kind {
        NodeKind::Select => "Selector".into(),
        NodeKind::Sequence => "Sequential".into(),
        NodeKind::Check(c) => super::panels::condition(*c),
        NodeKind::Act(t) => super::panels::task(*t).into(),
        NodeKind::Color([r, g, b]) => format!("#{r:02X}{g:02X}{b:02X}"),
        NodeKind::Texture { image, .. } | NodeKind::NormalMap { image, .. } => image
            .key()
            .unwrap_or("None selected")
            .trim_end_matches(".xrtex")
            .chars()
            .take(12)
            .collect(),
        NodeKind::Mix(w) => format!("{w} / 255"),
        NodeKind::Multiply => "Multiply".into(),
        NodeKind::Add => "Add".into(),
        NodeKind::PackedOrm => "R / G / B".into(),
        NodeKind::Emission => "Emission color".into(),
        NodeKind::Fresnel => "View edge".into(),
        NodeKind::Invert => "1 − RGB".into(),
        NodeKind::Checker(k) | NodeKind::Stripes(k) => format!("Density  {k}"),
        NodeKind::Finish { roughness, .. } => format!("Roughness {roughness}"),
        NodeKind::State { clip, .. } => clip.chars().take(12).collect(),
    }
}
pub(super) const POSES: [Pose; 5] = [
    Pose::Idle,
    Pose::Travel,
    Pose::Cast,
    Pose::Hurt,
    Pose::Fallen,
];
/// Summary buttons can target a state only when its pose is unambiguous.
/// Graphs with several states for one pose remain editable by node ID.
pub(super) fn pose_state(graph: &MotionGraph, pose: Pose) -> Option<(u32, &str)> {
    let mut matches = graph
        .graph
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            NodeKind::State {
                pose: kind, clip, ..
            } if *kind == pose => Some((node.id, clip.as_str())),
            _ => None,
        });
    let hit = matches.next()?;
    matches.next().is_none().then_some(hit)
}

fn input_number(v: f64, max: u32) -> io::Result<u32> {
    if !v.is_finite() || v.fract() != 0. || !(0.0..=f64::from(max)).contains(&v) {
        return Err(invalid(
            "Value out of range. Check frame count and condition",
        ));
    }
    Ok(v as u32)
}
fn guard_text(w: &Wire) -> String {
    match w.guard {
        Guard::Match => "Match target".into(),
        Guard::On(p) => format!("{p:?}"),
        Guard::After(t) => format!("{t} frames later"),
    }
}
pub(super) fn draw(
    ui: &mut Studio,
    map: &WorldMap,
    id: u32,
    mode: u8,
    selection: &mut Selection,
    session: Option<&play::Session>,
    cursor: Option<u64>,
) {
    let (g, attached) = graph(map, id, mode);
    if selection.object != Some(id)
        || g.node(selection.node).is_none()
        || (mode == 9 && super::materials::instance(map, id).is_some())
    {
        *selection = Selection {
            object: Some(id),
            node: g.entry,
            ..Default::default()
        };
    }
    selection.wire = selection
        .wire
        .filter(|&i| g.wires.get(i).is_some_and(|w| w.from == selection.node));
    let transition = if mode == 6 {
        session
            .and_then(|s| s.transition(id, cursor))
            .map(|t| t.event)
    } else {
        None
    };
    let mut predicted = None;
    if mode == 6 {
        if let Some(NodeKind::State { pose, clip, repeat }) =
            g.node(selection.node).map(|node| &node.kind)
        {
            ui.set_state_pose(format!("{pose:?}"));
            ui.set_state_clip(clip.clone());
            ui.set_state_loop(*repeat);
        }
        let edge = selection.wire.and_then(|i| g.wires.get(i));
        ui.set_edge_selected(edge.is_some());
        ui.set_edge_path(edge.map_or_else(String::new, |w| format!("#{} → #{}", w.from, w.to)));
        ui.set_edge_pose(
            edge.and_then(|w| match w.guard {
                Guard::On(pose) => Some(format!("{pose:?}")),
                _ => None,
            })
            .unwrap_or_default(),
        );
        ui.set_edge_blend(edge.map_or(0, |w| i64::from(w.blend)));
        ui.set_edge_priority(edge.map_or(1, |w| i64::from(w.priority)));
        ui.set_edge_advance(match edge.map(|w| w.advance).unwrap_or_default() {
            AdvanceMode::Auto => 0,
            AdvanceMode::Travel => 1,
            AdvanceMode::Disabled => 2,
        });
        ui.set_edge_after(
            edge.and_then(|w| {
                if let Guard::After(n) = w.guard {
                    Some(i64::from(n))
                } else {
                    None
                }
            })
            .unwrap_or(-1),
        );
        let probe = selection.probe.filter(|_| session.is_none());
        ui.set_probe_active(probe.is_some());
        let mut readout = MotionProbe::default();
        if let Some((pose, ticks)) = probe {
            readout.state = selection.node.into();
            readout.input_pose = format!("{pose:?}");
            readout.ticks = ticks.into();
            let mut matches = g.matching_transitions(selection.node, pose, ticks);
            if let Some(w) = matches.next() {
                predicted = Some(w.to);
                readout.path = format!("#{} → #{}", w.from, w.to);
                readout.guard = format!("{:?}", w.guard);
                readout.blend = w.blend.into();
                readout.other = matches.count() as i64;
            }
        }
        ui.set_motion_probe(readout);
    }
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
    if mode == 9
        && let Some(node) = g.node(selection.node)
    {
        let mut fields = Vec::new();
        let mut add = |label: &str, value: u8, minimum: i64, maximum: i64| {
            fields.push(crate::studio_ui::MaterialField {
                slot: fields.len() as i64,
                key: value.into(),
                label: label.into(),
                minimum,
                maximum,
            });
        };
        ui.set_material_node(node.id.into());
        ui.set_color_node(matches!(node.kind, NodeKind::Color(_)));
        ui.set_texture_node(matches!(
            node.kind,
            NodeKind::Texture { .. } | NodeKind::NormalMap { .. }
        ));
        ui.set_texture_label(caption(&node.kind));
        let title = match node.kind {
            NodeKind::Texture { u, v, turn, .. } => {
                add("U tiling", u, 1, 32);
                add("V tiling", v, 1, 32);
                add("Rotation × 90°", turn, 0, 3);
                "Texture sample"
            }
            NodeKind::NormalMap { strength, .. } => {
                add("Normal strength", strength, 0, 255);
                "Normal map"
            }
            NodeKind::Finish {
                roughness,
                metal,
                glow,
            } => {
                add("Roughness", roughness, 0, 255);
                add("Metallic", metal, 0, 255);
                add("Emission", glow, 0, 255);
                "Surface output"
            }
            NodeKind::Color([r, g, b]) => {
                add("Red", r, 0, 255);
                add("Green", g, 0, 255);
                add("Blue", b, 0, 255);
                ui.set_node_rgb(xrack_runtime::Color(u32::from_be_bytes([r, g, b, 255])));
                "Constant color"
            }
            NodeKind::Mix(w) => {
                add("Blend weight", w, 0, 255);
                "Blend"
            }
            NodeKind::Checker(k) => {
                add("Density", k, 1, 255);
                "Checkerboard"
            }
            NodeKind::Stripes(k) => {
                add("Density", k, 1, 255);
                "Stripes"
            }
            NodeKind::Multiply => "Multiply",
            NodeKind::Add => "Add",
            NodeKind::PackedOrm => "ORM",
            NodeKind::Emission => "Emission",
            NodeKind::Fresnel => "Fresnel",
            NodeKind::Invert => "Invert",
            _ => "Unknown",
        };
        ui.set_node_caption(format!("{title}   #{}", node.id));
        ui.set_material_fields(fields);
        let connected = g.wires.iter().filter(|w| w.from == node.id).count();
        let capacity = node.kind.material_inputs().unwrap_or_default();
        ui.set_material_inputs(format!(
            "{}  ·  Input {connected} / {capacity}",
            if node.id == g.entry {
                "Final output"
            } else {
                match node.kind {
                    NodeKind::PackedOrm => "Mask / Roughness / Metallic",
                    NodeKind::Emission => "Independent emission",
                    _ => "Color node",
                }
            }
        ));
    }
    let live = (mode == 9 && attached).then(|| g.dependencies(g.entry));
    ui.set_unused_nodes(
        live.as_ref()
            .map_or(0, |ids| (g.nodes.len() - ids.len()) as i64),
    );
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
                tag: if mode == 6 {
                    format!("{}#{}", if n.id == g.entry { "★ " } else { "" }, n.id)
                } else {
                    format!(
                        "{}#{}  {}",
                        if n.id == g.entry {
                            "★ "
                        } else if live.as_ref().is_some_and(|ids| !ids.contains(&n.id)) {
                            "Unused "
                        } else {
                            ""
                        },
                        n.id,
                        match n.kind {
                            NodeKind::Color(_) => "Color",
                            NodeKind::Texture { .. } => "Textures",
                            NodeKind::NormalMap { .. } => "Normal",
                            NodeKind::Mix(_) => "Blend",
                            NodeKind::Add | NodeKind::Multiply => "Color math",
                            NodeKind::Checker(_) => "Checkerboard",
                            NodeKind::Stripes(_) => "Stripes",
                            NodeKind::PackedOrm => "ORM",
                            NodeKind::Emission => "Emission",
                            NodeKind::Fresnel => "Fresnel",
                            NodeKind::Invert => "Invert",
                            NodeKind::Finish { .. } => "Surface output",
                            NodeKind::Select | NodeKind::Sequence => "Group",
                            NodeKind::Check(_) => "Condition",
                            NodeKind::Act(_) => "Action",
                            NodeKind::State { .. } => "State",
                        }
                    )
                },
                swatch: if let NodeKind::Color([r, g, b]) = n.kind {
                    xrack_runtime::Color(u32::from_be_bytes([r, g, b, 255]))
                } else {
                    xrack_runtime::Color(0)
                },
                chosen: selection.node == n.id,
                running: attached && current.or(predicted) == Some(n.id),
                output: !matches!(n.kind, NodeKind::Act(_)) && n.kind.material_inputs() != Some(0),
            })
            .collect(),
    );
    let mut paths = Vec::new();
    let mut rank = 0;
    for (i, w) in g.wires.iter().enumerate() {
        let traversed = transition
            .is_some_and(|e| e.from == w.from && e.to == w.to && e.guard == Some(w.guard));
        if mode == 6 && w.from != selection.node && !traversed {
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
            lit: if mode == 6 && w.advance == AdvanceMode::Disabled {
                false
            } else if mode == 6 && session.is_none() && selection.probe.is_some() {
                w.from == selection.node && Some(w.to) == predicted
            } else if mode == 6 && session.is_some() {
                traversed
            } else {
                w.from == selection.node
            },
            label: if w.from == selection.node {
                if mode == 9 {
                    if matches!(g.node(w.to).map(|n| &n.kind), Some(NodeKind::PackedOrm)) {
                        "ORM".into()
                    } else if matches!(g.node(w.to).map(|n| &n.kind), Some(NodeKind::Emission)) {
                        "E".into()
                    } else if matches!(
                        g.node(w.to).map(|v| &v.kind),
                        Some(NodeKind::NormalMap { .. })
                    ) {
                        "N".to_owned()
                    } else if rank == 1
                        || matches!(
                            g.node(w.from).map(|v| &v.kind),
                            Some(NodeKind::Finish { .. })
                        )
                    {
                        "A".to_owned()
                    } else {
                        "B".to_owned()
                    }
                } else if mode == 6 && w.advance == AdvanceMode::Disabled {
                    "×".into()
                } else {
                    rank.to_string()
                }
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
        format!("Link from #{from} · Select a destination or click the output again to cancel.")
    } else if let Some(w) = selection.wire.and_then(|i| g.wires.get(i)) {
        format!(
            "{} → {}     {}",
            w.from,
            w.to,
            if mode == 6 {
                format!("{} · Blend {} Frame", guard_text(w), w.blend)
            } else {
                "Evaluate in output order".into()
            }
        )
    } else if !attached {
        "Preview of current settings · Enable for graph control".into()
    } else {
        format!(
            "#{}   ·   {} nodes   ·   {} outputs",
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
        let id = self.selected.ok_or_else(|| invalid("Select an object"))?;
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
            return Err(invalid("Open the graph"));
        }
        let instance = (mode == 9)
            .then(|| super::materials::instance(self.doc.current(), id))
            .flatten();
        self.inspector.select_component(if instance.is_some() {
            "MaterialInstance"
        } else {
            name(mode)
        })?;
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
        let mut probe = selection.probe;
        if mode == 9 && !readonly && action == "graph-instance" && !attached {
            let (_, source) = self
                .copied_parent
                .filter(|(scene, k)| *scene == self.levels.index && *k != id)
                .ok_or_else(|| invalid("Copy the parent material in this scene"))?;
            let value = xrack_game::graph::MaterialInstance {
                source: xrack_ecs::EntityRef::new(source),
                ..Default::default()
            };
            let reg = self.inspector.registry();
            self.doc.edit(|map| {
                let mut entries = map.scene.components(id).cloned().unwrap_or_default();
                reg.attach_data(&mut entries, "MaterialInstance")
                    .map_err(io::Error::other)?;
                entries.insert(
                    "MaterialInstance".into(),
                    Inspection::collect(&value).stored,
                );
                map.set_components(id, entries)?;
                super::materials::validate(map)
            })?;
            self.inspector.select_component("MaterialInstance")?;
            *selection = Default::default();
            return Ok("Material instance created, Parameters follow parent");
        }
        if let Some(mut value) = instance {
            match action {
                "graph-material" => {
                    *selection = Default::default();
                    return Ok("Editing material instance");
                }
                "graph-reset-instance" | "graph-value" if !readonly => {
                    if action == "graph-value" {
                        if key != g.entry || !(0.0..=255.).contains(&b[0]) {
                            return Err(invalid("Edit surface parameters on the instance"));
                        }
                        let target = match a[1] as usize {
                            0 => &mut value.roughness,
                            1 => &mut value.metal,
                            2 => &mut value.glow,
                            _ => return Err(invalid("Invalid instance settings")),
                        };
                        *target = b[0].round() as i32;
                    } else {
                        value = xrack_game::graph::MaterialInstance {
                            source: value.source,
                            ..Default::default()
                        };
                    }
                    self.doc.edit(|map| {
                        let mut entries = map.scene.components(id).cloned().unwrap_or_default();
                        entries.insert(
                            "MaterialInstance".into(),
                            Inspection::collect(&value).stored,
                        );
                        map.set_components(id, entries)?;
                        super::materials::validate(map)
                    })?;
                    return Ok("Instance updated, Parent unchanged");
                }
                "graph-unique" if !readonly => {
                    let reg = self.inspector.registry();
                    self.doc.edit(|map| {
                        let mut entries = map.scene.components(id).cloned().unwrap_or_default();
                        entries.remove("MaterialInstance");
                        reg.attach_data(&mut entries, "MaterialGraph")
                            .map_err(io::Error::other)?;
                        entries.insert("MaterialGraph".into(), inspect(&g, 9).stored);
                        map.set_components(id, entries)
                    })?;
                    self.inspector.select_component("MaterialGraph")?;
                    *selection = Default::default();
                    return Ok("Independent material graph created");
                }
                _ => {
                    return Err(invalid(
                        "Edit nodes on the parent material, or detach material first",
                    ));
                }
            }
        }
        match action {
            "graph-open" | "graph-material" => {
                selected = g.entry;
                wire = None;
                link = None;
            }
            "graph-pose" | "graph-clip" | "graph-loop" if mode == 6 && attached && !readonly => {
                let Some(NodeKind::State { pose, clip, repeat }) = g
                    .nodes
                    .iter_mut()
                    .find(|node| node.id == start)
                    .map(|n| &mut n.kind)
                else {
                    return Err(invalid("Select a state first"));
                };
                match action {
                    "graph-pose" => {
                        *pose = POSES[(POSES.iter().position(|v| v == pose).unwrap_or_default()
                            + 1)
                            % POSES.len()];
                        *clip = play::read::<Animator>(map, id, "Animator")
                            .unwrap_or_default()
                            .clip(*pose)
                            .to_owned();
                        *repeat = matches!(pose, Pose::Idle | Pose::Travel);
                    }
                    "graph-clip" => {
                        let visual = play::visual(map, id).unwrap_or_default();
                        let model = visual
                            .model
                            .key()
                            .or_else(|| {
                                map.objects
                                    .iter()
                                    .find(|v| v.id == id)
                                    .map(|v| v.kind.as_str())
                            })
                            .and_then(|k| self.assets.get(k))
                            .ok_or_else(|| invalid("Bind an animated model"))?;
                        let names = model.animation_clip_selectors().snapshot();
                        if names.is_empty() {
                            return Err(invalid("Model has no animation clips"));
                        }
                        let next = names
                            .iter()
                            .position(|name| name == clip)
                            .map_or(0, |i| (i + 1) % names.len());
                        *clip = names[next].clone();
                    }
                    _ => *repeat = !*repeat,
                }
                wire = None;
                link = None;
                changed = true;
            }
            "graph-probe" if mode == 6 && attached && !readonly => {
                probe = Some((
                    POSES[input_number(a[0], 4)? as usize],
                    input_number(a[1], 60000)?,
                ));
            }
            "graph-probe-clear" if mode == 6 => {
                probe = None;
            }
            "graph-guard" | "graph-blend" | "graph-after" | "graph-advance" | "graph-priority"
                if mode == 6 && attached && !readonly =>
            {
                let w = wire
                    .and_then(|i| g.wires.get_mut(i))
                    .filter(|w| w.from == start)
                    .ok_or_else(|| invalid("Select a transition first"))?;
                match action {
                    "graph-advance" => {
                        w.advance = match w.advance {
                            AdvanceMode::Auto => AdvanceMode::Travel,
                            AdvanceMode::Travel => AdvanceMode::Disabled,
                            AdvanceMode::Disabled => AdvanceMode::Auto,
                        }
                    }
                    "graph-priority" => {
                        let priority = input_number(a[0], 999)? as u16;
                        if priority == 0 {
                            return Err(invalid("Motion priority must be positive"));
                        }
                        if w.priority == priority {
                            return Ok("No changes");
                        }
                        w.priority = priority;
                    }
                    "graph-blend" => w.blend = input_number(a[0], 500)?,
                    "graph-after" => w.guard = Guard::After(input_number(a[0], 60000)?),
                    _ => {
                        w.guard = match w.guard {
                            Guard::Match => Guard::On(Pose::Idle),
                            Guard::On(p) => POSES
                                .iter()
                                .skip_while(|&&v| v != p)
                                .nth(1)
                                .copied()
                                .map_or(Guard::After(15), Guard::On),
                            Guard::After(_) => Guard::Match,
                        }
                    }
                }
                changed = true;
                link = None;
            }
            "graph-preview-node" if mode == 9 && attached => {
                return Ok("Preview uses a separate output, Scene materials unchanged");
            }
            "graph-prune" if mode == 9 && attached && !readonly => {
                let used = g.dependencies(g.entry);
                if used.len() == g.nodes.len() {
                    return Ok("No unused nodes");
                }
                g.nodes.retain(|n| used.contains(&n.id));
                g.wires.retain(|w| used.contains(&w.from));
                if !used.contains(&selected) {
                    selected = g.entry;
                }
                changed = true;
                wire = None;
                link = None;
            }
            "graph-swap" if mode == 9 && attached && !readonly => {
                if !matches!(
                    g.node(start).map(|n| &n.kind),
                    Some(
                        NodeKind::Checker(_)
                            | NodeKind::Stripes(_)
                            | NodeKind::Add
                            | NodeKind::Mix(_)
                            | NodeKind::Multiply
                    )
                ) {
                    return Err(invalid("Select a node with two color inputs"));
                }
                let inputs = g
                    .wires
                    .iter()
                    .enumerate()
                    .filter_map(|(i, w)| (w.from == start).then_some(i))
                    .collect::<Vec<_>>();
                let [a, b] = inputs.as_slice() else {
                    return Err(invalid("Connect first A and B Two inputs"));
                };
                g.wires.swap(*a, *b);
                changed = true;
                wire = None;
                link = None;
            }
            "graph-copy" if mode == 9 && attached => {
                self.copied_parent = g
                    .node(g.entry)
                    .filter(|node| matches!(node.kind, NodeKind::Finish { .. }))
                    .map(|_| (self.levels.index, id));
                self.copied_material = Some(g);
                return Ok(
                    "Material graph copied, Paste into other objects or scenes in this project",
                );
            }
            "graph-paste" if mode == 9 && !readonly => {
                g = self
                    .copied_material
                    .clone()
                    .ok_or_else(|| invalid("Copy a material graph first"))?;
                selected = g.entry;
                wire = None;
                link = None;
                changed = true;
            }
            "graph-texture" if !readonly && mode == 9 && attached && start == key => {
                let node = g
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == start)
                    .ok_or_else(|| invalid("Invalid node"))?;
                let (NodeKind::Texture { image, .. } | NodeKind::NormalMap { image, .. }) =
                    &mut node.kind
                else {
                    return Err(invalid("Select a texture or normal node"));
                };
                if self.images.is_empty() {
                    return Err(invalid("Import first PNG Textures"));
                }
                let next = image
                    .key()
                    .and_then(|old| self.images.keys().position(|k| k == old))
                    .map_or(0, |i| i + 1);
                *image = xrack_ecs::AssetRef::new(
                    self.images
                        .keys()
                        .nth(next)
                        .map(String::as_str)
                        .unwrap_or(""),
                )
                .map_err(io::Error::other)?;
                changed = true;
                wire = None;
                link = None;
            }
            "graph-textured" if mode == 9 && !readonly && !attached => {
                let is_normal = |name: &str| {
                    let s = name
                        .trim_end_matches(".xrtex")
                        .trim_end_matches(".png")
                        .to_ascii_lowercase();
                    s.ends_with("_n") || s.contains("normal")
                };
                let base = self
                    .images
                    .keys()
                    .find(|name| !is_normal(name))
                    .ok_or_else(|| invalid("Import a color texture"))?;
                let asset = |name: &str| xrack_ecs::AssetRef::new(name).map_err(io::Error::other);
                g = Graph::default();
                let finish = g
                    .add(
                        NodeKind::Finish {
                            roughness: 112,
                            metal: 24,
                            glow: 0,
                        },
                        42,
                        126,
                    )
                    .map_err(invalid)?;
                let tex = g
                    .add(
                        NodeKind::Texture {
                            image: asset(base)?,
                            u: 3,
                            v: 2,
                            turn: 0,
                        },
                        276,
                        58,
                    )
                    .map_err(invalid)?;
                g.connect(
                    Domain::Material,
                    Wire {
                        from: finish,
                        to: tex,
                        ..Default::default()
                    },
                )
                .map_err(invalid)?;
                if let Some(normal) = self.images.keys().find(|name| is_normal(name)) {
                    let norm = g
                        .add(
                            NodeKind::NormalMap {
                                image: asset(normal)?,
                                strength: 128,
                            },
                            276,
                            210,
                        )
                        .map_err(invalid)?;
                    g.connect(
                        Domain::Material,
                        Wire {
                            from: finish,
                            to: norm,
                            ..Default::default()
                        },
                    )
                    .map_err(invalid)?;
                }
                selected = tex;
                wire = None;
                link = None;
                changed = true;
            }
            "graph-enable" if !readonly => {
                changed = true;
            }
            "graph-example" if mode == 9 && !readonly && !attached => {
                g = Graph::default();
                let finish = g
                    .add(
                        NodeKind::Finish {
                            roughness: 100,
                            metal: 42,
                            glow: 18,
                        },
                        14,
                        135,
                    )
                    .map_err(invalid)?;
                let pattern = g.add(NodeKind::Checker(8), 174, 135).map_err(invalid)?;
                let a = g
                    .add(NodeKind::Color([23, 92, 136]), 340, 60)
                    .map_err(invalid)?;
                let b = g
                    .add(NodeKind::Color([245, 171, 68]), 340, 210)
                    .map_err(invalid)?;
                for (from, to) in [(finish, pattern), (pattern, a), (pattern, b)] {
                    g.connect(
                        Domain::Material,
                        Wire {
                            from,
                            to,
                            ..Default::default()
                        },
                    )
                    .map_err(invalid)?;
                }
                selected = finish;
                wire = None;
                link = None;
                changed = true;
            }
            "graph-value" | "graph-rgb"
                if mode == 9
                    && !readonly
                    && attached
                    && start == key
                    && selection.object == Some(id) =>
            {
                let node = g
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == key)
                    .ok_or_else(|| invalid("Node removed"))?;
                let byte = |n: f64| -> io::Result<u8> {
                    if (0.0..=255.).contains(&n) {
                        Ok(n.round() as u8)
                    } else {
                        Err(invalid(
                            "Material parameter must be within 0 to 255 between",
                        ))
                    }
                };
                if action == "graph-rgb" {
                    let NodeKind::Color(rgb) = &mut node.kind else {
                        return Err(invalid("Select a color node first"));
                    };
                    *rgb = [byte(a[1])?, byte(b[0])?, byte(b[1])?];
                } else {
                    let channel = byte(a[1])?;
                    let value = byte(b[0])?;
                    let field = match (&mut node.kind, channel) {
                        (NodeKind::Color(rgb), 0..=2) => &mut rgb[channel as usize],
                        (NodeKind::Finish { roughness, .. }, 0) => roughness,
                        (NodeKind::Finish { metal, .. }, 1) => metal,
                        (NodeKind::Finish { glow, .. }, 2) => glow,
                        (NodeKind::Texture { u, .. }, 0) if (1..=32).contains(&value) => u,
                        (NodeKind::Texture { v, .. }, 1) if (1..=32).contains(&value) => v,
                        (NodeKind::Texture { turn, .. }, 2) if value < 4 => turn,
                        (NodeKind::NormalMap { strength, .. }, 0) => strength,
                        (NodeKind::Mix(w), 0) => w,
                        (NodeKind::Checker(k) | NodeKind::Stripes(k), 0) if value > 0 => k,
                        _ => return Err(invalid("Invalid material parameter")),
                    };
                    if *field == value {
                        return Ok("No changes");
                    }
                    *field = value;
                }
                changed = true;
                wire = None;
                link = None;
            }
            "graph-connect" if !readonly && attached => {
                let to = a[1] as u32;
                g.connect(
                    domain(mode),
                    Wire {
                        from: key,
                        to,
                        blend: 5,
                        ..Default::default()
                    },
                )
                .map_err(invalid)?;
                selected = key;
                wire = Some(g.wires.len() - 1);
                link = None;
                changed = true;
            }
            "graph-output" if !readonly && attached => {
                if g.node(key).is_none() {
                    return Err(invalid("Invalid start"));
                }
                link = if link == Some(key) { None } else { Some(key) };
                selected = key;
                wire = None;
            }
            "graph-node" => {
                if g.node(key).is_none() {
                    return Err(invalid("Invalid node"));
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
                        .ok_or_else(|| invalid("Invalid node"))?;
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
                    return Err(invalid("No outgoing links"));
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
                    .ok_or_else(|| invalid("Link not found"))?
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
                    match key {
                        0 => NodeKind::Color([255, 255, 255]),
                        1 => NodeKind::Mix(128),
                        2 => NodeKind::Multiply,
                        3 => NodeKind::Add,
                        4 => NodeKind::Checker(8),
                        5 => NodeKind::Stripes(8),
                        6 => NodeKind::Finish {
                            roughness: 140,
                            metal: 0,
                            glow: 0,
                        },
                        7 | 8 => {
                            let image = xrack_ecs::AssetRef::new(
                                self.images.keys().next().map(String::as_str).unwrap_or(""),
                            )
                            .map_err(io::Error::other)?;
                            if key == 7 {
                                NodeKind::Texture {
                                    image,
                                    u: 1,
                                    v: 1,
                                    turn: 0,
                                }
                            } else {
                                NodeKind::NormalMap {
                                    image,
                                    strength: 128,
                                }
                            }
                        }
                        9 => NodeKind::PackedOrm,
                        10 => NodeKind::Emission,
                        11 => NodeKind::Fresnel,
                        12 => NodeKind::Invert,
                        _ => return Err(invalid("Invalid material node")),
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
                        .ok_or_else(|| invalid("No selected node"))?
                        .kind
                        .clone()
                } else {
                    kind
                };
                let columns = if mode == 9 { 3 } else { 5 };
                let (x, y) = (0..columns * 48)
                    .map(|i| (8 + (i % columns) * 141, 10 + (i / columns) * 84))
                    .find(|&(x, y)| {
                        !g.nodes
                            .iter()
                            .any(|n| n.x.abs_diff(x) < 115 && n.y.abs_diff(y) < 52)
                    })
                    .ok_or_else(|| invalid("Arrange nodes first"))?;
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
            "graph-unlink" | "graph-promote" | "graph-demote" if !readonly && attached => {
                let i = wire
                    .filter(|i| g.wires.get(*i).is_some_and(|w| w.from == start))
                    .ok_or_else(|| invalid("Click Toggle link first"))?;
                if action == "graph-unlink" {
                    g.wires.remove(i);
                    wire = None;
                } else {
                    let j = if action == "graph-demote" {
                        (i + 1..g.wires.len())
                            .find(|&j| g.wires[j].from == start)
                            .ok_or_else(|| invalid("Already the last link"))?
                    } else {
                        (0..i)
                            .rev()
                            .find(|&j| g.wires[j].from == start)
                            .ok_or_else(|| invalid("Already first link"))?
                    };
                    g.wires.swap(i, j);
                    wire = Some(j);
                }
                changed = true;
                link = None;
            }
            _ => return Err(invalid("Enable graph first. Stop play to edit")),
        }
        let data = inspect(&g, mode);
        let prefix = if let Some(i) = wire {
            format!("graph.wires[{i}].guard")
        } else {
            let i = g
                .nodes
                .iter()
                .position(|n| n.id == selected)
                .ok_or_else(|| invalid("Invalid node"))?;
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
                map.set_components(id, fields)?;
                if mode == 6 {
                    super::workbench::blend::validate_states(map, id)?;
                }
                if mode == 9 {
                    super::materials::validate(map)?;
                }
                Ok::<_, io::Error>(())
            })?;
        }
        *selection = Selection {
            object: Some(id),
            node: selected,
            wire,
            source: link,
            probe,
        };
        self.inspector.select_page(field_index / 3);
        if mode == 6
            && matches!(
                action,
                "graph-node" | "graph-edge" | "graph-wire" | "graph-new" | "graph-clone"
            )
        {
            self.motion_monitor.inspect();
        }
        Ok(if mode == 6 { "" } else { "Graph updated" })
    }
}
