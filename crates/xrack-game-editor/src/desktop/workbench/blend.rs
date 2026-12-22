//! The preview and the running scene feed the same normalized phase and
//! cumulative weights into Model3D's crossfade and full-body blend layer.
use super::{BenchData, Editor, Entry, Inspection, Studio, WorldMap, invalid, play, row};
use crate::studio_ui::SpaceMix;
use std::io;
use xrack_game::{
    animation::{Animator, BlendAxis, BlendNode, BlendPoint, BlendSpace, Triangulation},
    animation::{StateBlend, StateBlends},
    graph::{MotionGraph, NodeKind},
};
use xrack_runtime::scene3d::MeshAsset3D;

pub(super) const NAME: &str = "BlendSpace";

pub(crate) use crate::motion::blend::Grids;
use crate::motion::blend::{mix, tree_mix};
pub(crate) fn layer(l: xrack_game::animation::LayerSample) -> crate::studio_ui::SpaceLayer {
    crate::studio_ui::SpaceLayer {
        clip: l.clip,
        time: l.time,
        looping: l.looping,
        weight: l.weight,
        mode: l.mode.name().into(),
        root_node: l.root,
    }
}
pub(crate) fn project(m: crate::motion::blend::SpaceMix) -> SpaceMix {
    SpaceMix {
        center: m.center,
        side: m.side,
        vertical: m.vertical,
        base_time: m.base_time,
        side_time: m.side_time,
        vertical_time: m.vertical_time,
        base_length: m.base_length,
        side_length: m.side_length,
        vertical_length: m.vertical_length,
        side_weight: m.side_weight,
        vertical_weight: m.vertical_weight,
        x: m.x,
        y: m.y,
        layers: m.layers.into_iter().map(layer).collect::<Vec<_>>().into(),
    }
}

pub(crate) fn validate_states(map: &WorldMap, id: u32) -> io::Result<()> {
    if let Some(bindings) = play::read::<StateBlends>(map, id, "StateBlends") {
        let graph = play::read::<MotionGraph>(map, id, "MotionGraph")
            .ok_or_else(|| invalid("State blending requires an animation graph"))?;
        bindings.validate(&graph).map_err(invalid)?;
    }
    Ok(())
}
pub(super) fn load_space(map: &WorldMap, id: u32, node: u32) -> BlendSpace {
    play::read::<StateBlends>(map, id, "StateBlends")
        .and_then(|bindings| bindings.get(node).cloned())
        .unwrap_or_else(|| initial(map, id))
}
pub(super) fn initial(map: &WorldMap, id: u32) -> BlendSpace {
    play::read(map, id, NAME).unwrap_or_else(|| {
        let anim = play::read::<Animator>(map, id, "Animator").unwrap_or_default();
        BlendSpace {
            center: anim.idle,
            left: anim.travel.clone(),
            right: anim.travel.clone(),
            forward: anim.travel.clone(),
            back: anim.travel,
            ..Default::default()
        }
    })
}
pub(super) fn validate(space: &BlendSpace, mesh: &MeshAsset3D) -> io::Result<()> {
    if !space.tree.is_empty()
        && !space.mask_root.is_empty()
        && !super::transfer::joints(mesh)
            .iter()
            .any(|(i, _)| space.mask_root == format!("#{i}"))
    {
        return Err(invalid("Blend mask bone not found. Select again"));
    }
    let names = if !space.tree.is_empty() {
        space.contributions([0., 0.]).map_err(invalid)?;
        space
            .tree
            .iter()
            .filter(|n| n.axis == BlendAxis::Clip)
            .map(|n| n.clip.as_str())
            .chain([space.center.as_str()])
            .collect()
    } else if space.points.is_empty() {
        space.clips().to_vec()
    } else {
        Triangulation::build(&space.points).map_err(invalid)?;
        space
            .points
            .iter()
            .map(|p| p.clip.as_str())
            .chain([space.center.as_str()])
            .collect()
    };
    if let Some(name) = names
        .into_iter()
        .find(|c| c.is_empty() || mesh.animation_duration(c) <= 0.)
    {
        return Err(io::Error::other(format!(
            "No valid clips for blend space {name}"
        )));
    }
    Ok(())
}

impl Editor {
    pub(super) fn publish_space(
        &self,
        data: &mut BenchData,
        rows: &mut Vec<Entry>,
        lines: &mut Vec<Entry>,
    ) {
        let b = &self.bench;
        if let Some(id) = b.actor {
            data.state_label = "Default move".into();
            if let Some(graph) = play::read::<MotionGraph>(self.doc.current(), id, "MotionGraph") {
                data.has_states = true;
                data.state_bound = b.blend_state != 0;
                if data.state_bound {
                    let saved = play::read::<StateBlends>(self.doc.current(), id, "StateBlends")
                        .is_some_and(|s| s.get(b.blend_state).is_some());
                    data.state_label = match graph.graph.node(b.blend_state).map(|n| &n.kind) {
                        Some(NodeKind::State { pose, .. }) => format!(
                            "{} #{id} · {pose:?}",
                            if saved { "●" } else { "○" },
                            id = b.blend_state
                        ),
                        _ => "State deleted".into(),
                    };
                }
            }
        }
        let space = &b.space;
        if !space.tree.is_empty() {
            let input = space.input([0., 0.]);
            let pos = if space.automatic {
                [
                    f64::from(space.horizontal) * 0.01,
                    f64::from(space.vertical) * 0.01,
                ]
            } else {
                input
            };
            data.tree = true;
            data.mask = super::transfer::joints(&data.model)
                .into_iter()
                .find(|(i, _)| space.mask_root == format!("#{i}"))
                .map_or_else(|| "Full body".into(), |(_, name)| name);
            let mut graph = Vec::new();
            let mut parents = Vec::<usize>::new();
            let mut leaf = 0;
            let mut cells = vec![(0., 0.); space.tree.len()];
            let mut connectors = Vec::new();
            if let Some(node) = space.tree.get(b.direction) {
                data.tree_leaf = node.axis == BlendAxis::Clip;
                data.tree_fixed = node.axis == BlendAxis::Weight;
                for (i, name) in data
                    .model
                    .animation_clip_selectors()
                    .snapshot()
                    .iter()
                    .enumerate()
                {
                    row(
                        rows,
                        i as i64,
                        name.clone(),
                        node.clip == *name && data.tree_leaf,
                    );
                }
            }
            data.auto_speed = space.automatic;
            data.full_speed = space.speed.into();
            if let Err(e) = validate(space, &data.model) {
                data.warning = true;
                data.info = e.to_string();
            }
            if let Ok(weights) = space.contributions(pos) {
                for (i, (n, c)) in space.tree.iter().zip(&weights).enumerate() {
                    let end = weights
                        .iter()
                        .skip(i + 1)
                        .position(|v| v.depth <= c.depth)
                        .map_or(weights.len(), |d| i + 1 + d);
                    let span = space.tree[i..end]
                        .iter()
                        .filter(|v| v.axis == BlendAxis::Clip)
                        .count();
                    cells[i] = (
                        (16. + c.depth as f64 * 177. + n.layout_x as f64).clamp(5., 2200.),
                        (14. + (leaf as f64 + (span - 1) as f64 * 0.5) * 85. + n.layout_y as f64)
                            .clamp(5., 2200.),
                    );
                    if n.axis == BlendAxis::Clip {
                        leaf += 1;
                    }
                    parents.truncate(c.depth);
                    if let Some(&parent) = parents.last() {
                        connectors.push((parent, i));
                    }
                    parents.push(i);
                }
                for (i, (node, p)) in space.tree.iter().zip(weights).enumerate() {
                    let text = match node.axis {
                        BlendAxis::Clip => node.clip.clone(),
                        BlendAxis::Speed => "Speed".into(),
                        BlendAxis::Horizontal => "Horizontal X".into(),
                        BlendAxis::Vertical => "Vertical Y".into(),
                        BlendAxis::Weight => format!("Pin {}%", node.weight),
                    };
                    graph.push(crate::studio_ui::BlendCard {
                        slot: i as i64,
                        x: cells[i].0,
                        y: cells[i].1,
                        weight: p.weight,
                        label: text.clone(),
                        selected: i == b.direction,
                        leaf: node.axis == BlendAxis::Clip,
                    });
                    row(
                        lines,
                        i as i64,
                        format!(
                            "{}{}  {}%",
                            "  ".repeat(p.depth),
                            text,
                            (p.weight * 100.).round() as i64
                        ),
                        i == b.direction,
                    );
                    if i == b.direction && !data.warning {
                        data.info = if data.tree_leaf {
                            "Select a clip or split a leaf".into()
                        } else if data.tree_fixed {
                            format!("B Weight {}%", node.weight)
                        } else {
                            format!("Range {} … {}%", node.low, node.high)
                        };
                    }
                }
            }
            data.tree_nodes = graph.into();
            use std::fmt::Write;
            for (parent, child) in connectors {
                let (a, b) = cells[parent];
                let (c, d) = cells[child];
                let (x, y, u, v) = (a + 134., b + 27., c, d + 27.);
                let _ = write!(
                    data.tree_path,
                    "M{x} {y} C{} {y} {} {v} {u} {v} ",
                    x + 30.,
                    u - 30.
                );
            }
            if let Some(mix) = tree_mix(&data.model, space, pos, None) {
                data.clip = mix.center.clone();
                data.mix = project(mix);
                data.duration = data.model.animation_duration(&space.center);
                data.stats = format!(
                    "Blend tree   ·   {} nodes    /    {} active clips",
                    space.tree.len(),
                    space.tree_clips(pos).map_or(0, |v| v.len())
                );
            }
            return;
        }
        let custom = !space.points.is_empty();
        data.free_space = custom;
        let clips = if custom {
            space.points.iter().map(|p| p.clip.as_str()).collect()
        } else {
            space.clips().to_vec()
        };
        for (i, name) in data
            .model
            .animation_clip_selectors()
            .snapshot()
            .iter()
            .enumerate()
        {
            row(
                rows,
                i as i64,
                name.clone(),
                clips.get(b.direction).is_some_and(|c| *c == name),
            );
        }
        if custom {
            use std::fmt::Write;
            let coord = |i: usize| {
                let p = &space.points[i];
                (130. + f64::from(p.x) * 1.01, 114. - f64::from(p.y) * 1.01)
            };
            if let Ok(grid) = Triangulation::build(&space.points) {
                let mut edges = std::collections::BTreeSet::new();
                for &[a, b, c] in grid.triangles() {
                    for [u, v] in [[a, b], [b, c], [c, a]] {
                        edges.insert([u.min(v), u.max(v)]);
                    }
                }
                edges.extend(grid.boundary().iter().copied());
                for [a, b] in edges {
                    let (x, y) = coord(a);
                    let (u, v) = coord(b);
                    let _ = write!(data.curve, "M{x:.1} {y:.1} L{u:.1} {v:.1} ");
                }
            }
            for (i, p) in space.points.iter().enumerate() {
                let (x, y) = coord(i);
                let chosen = i == b.direction;
                let path = if chosen {
                    &mut data.code
                } else {
                    &mut data.dots
                };
                let _ = write!(path, "M{x:.1} {:.1} v8 ", y - 4.);
                row(
                    lines,
                    i as i64,
                    format!("{}   {}   ({}, {})", i + 1, p.clip, p.x, p.y),
                    chosen,
                );
            }
        } else {
            for (i, label) in ["Center", "Left", "Right", "Forward", "Back"]
                .iter()
                .enumerate()
            {
                row(
                    lines,
                    i as i64,
                    format!("{label}   {}", clips[i]),
                    i == b.direction,
                );
            }
        }
        let pos = [space.horizontal as f64 / 100., space.vertical as f64 / 100.];
        let p = space.at(pos);
        data.mix = project(mix(&data.model, p, 0., &space.center));
        if custom {
            [data.mix.x, data.mix.y] = pos;
        }
        data.clip = p.clips[0].into();
        data.duration = data.model.animation_duration(&data.clip);
        data.auto_speed = space.automatic;
        data.full_speed = space.speed.into();
        let [a, x, y] = p.weights.map(|n| n * 100.);
        data.stats = if custom {
            format!(
                "{} {a:.0}%    {} {x:.0}%    {} {y:.0}%",
                p.clips[0], p.clips[1], p.clips[2]
            )
        } else {
            format!("Center  {a:.0}%      Horizontal  {x:.0}%      Vertical  {y:.0}%")
        };
        data.info = match validate(space, &data.model) {
            Ok(()) if custom => {
                "Choose a sample to assign a clip. Drag the playhead to move or insert a key."
                    .into()
            }
            Ok(()) => "Choose direction and clip. Drag diamond to preview.".into(),
            Err(e) => {
                data.warning = true;
                e.to_string()
            }
        };
    }
    pub(super) fn change_space(
        &mut self,
        ui: &Studio,
        index: i64,
        action: &str,
        pos: [f64; 2],
    ) -> io::Result<&'static str> {
        let b = &mut self.bench;
        let id = b.actor.ok_or_else(|| invalid("Select an object"))?;
        let space = &mut b.space;
        match action {
            "wb-space-state" => {
                let graph = play::read::<MotionGraph>(self.doc.current(), id, "MotionGraph")
                    .ok_or_else(|| invalid("Animation graph required"))?;
                let nodes = std::iter::once(0)
                    .chain(graph.graph.nodes.iter().map(|n| n.id))
                    .collect::<Vec<_>>();
                b.blend_state = nodes
                    .iter()
                    .position(|n| *n == b.blend_state)
                    .map_or(0, |i| nodes[(i + 1) % nodes.len()]);
                return Ok("Target switched. Keep draft · Click Load for saved settings");
            }
            "wb-space-load" => {
                *space = load_space(self.doc.current(), id, b.blend_state);
                b.direction = 0;
                return Ok("Target settings loaded · Unbound states start with default movement");
            }
            "wb-pick" => {
                let rows = ui.get_work_rows();
                let name = rows
                    .get(index as usize)
                    .ok_or_else(|| invalid("Select a clip"))?
                    .label
                    .clone();
                if !space.tree.is_empty() {
                    let leaf = space
                        .tree
                        .get_mut(b.direction)
                        .filter(|n| n.axis == BlendAxis::Clip)
                        .ok_or_else(|| invalid("Select a leaf first"))?;
                    leaf.clip = name;
                    return Ok("Blend clip replaced");
                }
                if let Some(point) = space.points.get_mut(b.direction) {
                    point.clip = name;
                    return Ok("Sample clip updated");
                }
                let dest = match b.direction {
                    0 => &mut space.center,
                    1 => &mut space.left,
                    2 => &mut space.right,
                    3 => &mut space.forward,
                    _ => &mut space.back,
                };
                *dest = name;
            }
            "wb-space-slot" if (index as usize) < ui.get_work_lines().len() => {
                b.direction = index as usize
            }
            "wb-space-mask" if !space.tree.is_empty() => {
                let joints = super::transfer::joints(&ui.get_work_data().model);
                if joints.is_empty() && space.mask_root.is_empty() {
                    return Err(invalid("No available bones"));
                }
                let next = joints
                    .iter()
                    .position(|(i, _)| space.mask_root == format!("#{i}"))
                    .map_or(0, |i| i + 1);
                space.mask_root = joints
                    .get(next)
                    .map_or_else(String::new, |(i, _)| format!("#{i}"));
            }
            "wb-space-position" if pos.iter().all(|n| n.is_finite()) => {
                let node = space
                    .tree
                    .get_mut(b.direction)
                    .ok_or_else(|| invalid("Select a tree node"))?;
                node.layout_x = (node.layout_x as f64 + pos[0]).round().clamp(-2400., 2400.) as i32;
                node.layout_y = (node.layout_y as f64 + pos[1]).round().clamp(-2400., 2400.) as i32;
            }
            "wb-space-arrange" => {
                for n in &mut space.tree {
                    n.layout_x = 0;
                    n.layout_y = 0;
                }
            }
            "wb-space-exchange" => {
                space
                    .swap_branches(b.direction, index as usize)
                    .map_err(invalid)?;
                b.direction = 0;
            }
            "wb-space-tree" => {
                if space.tree.is_empty() {
                    space.tree = vec![
                        BlendNode {
                            axis: BlendAxis::Speed,
                            ..Default::default()
                        },
                        BlendNode::clip(&space.center),
                        BlendNode::clip(&space.forward),
                    ];
                } else {
                    space.tree.clear();
                    space.mask_root.clear();
                }
                b.direction = 0;
            }
            "wb-space-split" | "wb-space-collapse" | "wb-space-branch" | "wb-space-low"
            | "wb-space-high" | "wb-space-weight" => {
                let mut next = space.clone();
                let slot = b.direction;
                let n = next
                    .tree
                    .get_mut(slot)
                    .ok_or_else(|| invalid("Select a tree node"))?;
                match action {
                    "wb-space-split" if n.axis == BlendAxis::Clip => {
                        let leaf = n.clone();
                        next.tree.splice(
                            slot..=slot,
                            [
                                BlendNode {
                                    axis: BlendAxis::Horizontal,
                                    low: -100,
                                    ..Default::default()
                                },
                                leaf,
                                BlendNode::clip(&space.forward),
                            ],
                        );
                    }
                    "wb-space-collapse" if n.axis != BlendAxis::Clip => {
                        let depths = space.contributions([0., 0.]).map_err(invalid)?;
                        let end = depths
                            .iter()
                            .enumerate()
                            .skip(slot + 1)
                            .find(|(_, p)| p.depth <= depths[slot].depth)
                            .map_or(depths.len(), |(i, _)| i);
                        let leaf = space.tree[slot..end]
                            .iter()
                            .find(|n| n.axis == BlendAxis::Clip)
                            .ok_or_else(|| invalid("Missing clip"))?
                            .clone();
                        next.tree.splice(slot..end, [leaf]);
                    }
                    "wb-space-branch" if n.axis != BlendAxis::Clip => {
                        n.axis = match n.axis {
                            BlendAxis::Speed => BlendAxis::Horizontal,
                            BlendAxis::Horizontal => BlendAxis::Vertical,
                            BlendAxis::Vertical => BlendAxis::Weight,
                            _ => BlendAxis::Speed,
                        };
                        n.low = if n.axis == BlendAxis::Speed { 0 } else { -100 };
                        n.high = 100;
                    }
                    "wb-space-low" if n.axis != BlendAxis::Clip => {
                        n.low += 5 * index.signum() as i32
                    }
                    "wb-space-high" if n.axis != BlendAxis::Clip => {
                        n.high += 5 * index.signum() as i32
                    }
                    "wb-space-weight" if n.axis == BlendAxis::Weight => {
                        n.weight += 5 * index.signum() as i32
                    }
                    _ => return Err(invalid("Operation unsupported on this node")),
                }
                next.contributions([0., 0.]).map_err(invalid)?;
                *space = next;
            }
            "wb-space-free" if space.tree.is_empty() => {
                if space.points.is_empty() {
                    space.points = space
                        .clips()
                        .into_iter()
                        .zip([[0, 0], [-100, 0], [100, 0], [0, 100], [0, -100]])
                        .map(|(clip, [x, y])| BlendPoint {
                            clip: clip.into(),
                            x,
                            y,
                        })
                        .collect();
                } else {
                    space.points.clear();
                }
                b.direction = 0;
            }
            "wb-space-move" | "wb-space-add" | "wb-space-delete" => {
                let mut draft = space.points.clone();
                let mut next = b.direction;
                let p = draft
                    .get_mut(next)
                    .ok_or_else(|| invalid("Select a sample"))?;
                p.x = space.horizontal;
                p.y = space.vertical;
                if action == "wb-space-add" {
                    let new = p.clone();
                    *p = space.points[next].clone();
                    next = draft.len();
                    draft.push(new);
                } else if action == "wb-space-delete" {
                    draft.remove(next);
                    next = next.saturating_sub(1);
                }
                Triangulation::build(&draft).map_err(invalid)?;
                space.points = draft;
                b.direction = next;
            }
            "wb-space-pad" if pos.iter().all(|n| n.is_finite()) => {
                let [x, y] = if space.tree.is_empty() && space.points.is_empty() {
                    space.at(pos).position
                } else {
                    pos.map(|v| v.clamp(-1., 1.))
                };
                space.horizontal = (x * 100.).round() as i32;
                space.vertical = (y * 100.).round() as i32;
            }
            "wb-space-speed" => space.speed = index.clamp(1, 100000) as i32,
            "wb-space-auto" => space.automatic = !space.automatic,
            "wb-space-apply" | "wb-space-remove" => {
                let mut data = self
                    .doc
                    .current()
                    .scene
                    .components(id)
                    .cloned()
                    .unwrap_or_default();
                if b.blend_state != 0 {
                    let mut states =
                        play::read::<StateBlends>(self.doc.current(), id, "StateBlends")
                            .unwrap_or_default();
                    let node = b.blend_state;
                    let existed = states.get(node).is_some();
                    states.entries.retain(|s| s.node != node);
                    if action == "wb-space-apply" {
                        validate(space, &ui.get_work_data().model)?;
                        states.entries.push(StateBlend {
                            node,
                            space: space.clone(),
                        });
                        states.entries.sort_by_key(|b| b.node);
                    } else if !existed {
                        return Err(invalid("State not bound"));
                    }
                    if states.entries.is_empty() {
                        data.remove("StateBlends");
                    } else {
                        data.insert("StateBlends".into(), Inspection::collect(&states).stored);
                    }
                    self.doc.edit(|m| {
                        m.set_components(id, data)?;
                        self.inspector.validate(m)
                    })?;
                    *space = load_space(self.doc.current(), id, node);
                    b.direction = 0;
                    return Ok(if action == "wb-space-apply" {
                        "Blend bound to current state"
                    } else {
                        "State binding removed"
                    });
                }
                if action == "wb-space-apply" {
                    validate(space, &ui.get_work_data().model)?;
                    self.inspector
                        .registry()
                        .attach_data(&mut data, NAME)
                        .map_err(io::Error::other)?;
                    data.insert(NAME.into(), Inspection::collect(space).stored);
                } else if data.remove(NAME).is_none() {
                    return Err(invalid("No blend space on this object"));
                }
                self.doc.edit(|m| {
                    m.set_components(id, data)?;
                    self.inspector.validate(m)
                })?;
                b.space = initial(self.doc.current(), id);
                b.direction = 0;
                return Ok(if action == "wb-space-apply" {
                    "Movement blend applied, Undoable"
                } else {
                    "Restored Animator Clip playback"
                });
            }
            _ => return Err(invalid("Invalid blend action")),
        }
        Ok("Blend preview · Apply to current object")
    }
}
