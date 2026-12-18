//! The preview and the running scene feed the same normalized phase and
//! cumulative weights into Model3D's crossfade and full-body blend layer.
use super::{BenchData, Editor, Entry, Inspection, Studio, WorldMap, invalid, play, row};
use std::io;
use studio_ui::SpaceMix;
use xrack_game::{
    animation::{
        Animator, BlendAxis, BlendNode, BlendPoint, BlendSpace, Player, Pose, SpaceSample,
        Triangulation,
    },
    animation::{StateBlend, StateBlends},
    graph::{MotionGraph, NodeKind},
    transform::GlobalTransform,
};
use xrack_runtime::scene3d::MeshAsset3D;

pub(super) const NAME: &str = "BlendSpace";

fn mix(mesh: &MeshAsset3D, p: SpaceSample<'_>, seconds: f64, reference: &str) -> SpaceMix {
    let [center, side, vertical] = p.clips;
    let [side_weight, vertical_weight] = p.factors();
    let [base_length, dx, dy] = p.clips.map(|n| mesh.animation_duration(n));
    let duration = mesh.animation_duration(reference);
    let phase = if duration > 0. {
        seconds.rem_euclid(duration) / duration
    } else {
        0.
    };
    SpaceMix {
        layers: Default::default(),
        center: center.into(),
        base_length,
        base_time: base_length * phase,
        side: side.into(),
        vertical: vertical.into(),
        side_weight,
        vertical_weight,
        side_length: dx,
        vertical_length: dy,
        side_time: dx * phase,
        vertical_time: dy * phase,
        x: p.position[0],
        y: p.position[1],
    }
}

fn tree_mix(
    mesh: &MeshAsset3D,
    space: &BlendSpace,
    input: [f64; 2],
    seconds: Option<f64>,
) -> Option<SpaceMix> {
    let clips = space.tree_clips(input).ok()?;
    let &(first, mut total) = clips.first()?;
    let period = mesh.animation_duration(&space.center).max(0.001);
    // Preview stores durations. The .xr clock samples these at its current phase.
    let phase = seconds.map_or(1., |t| t.rem_euclid(period) / period);
    if !space.mask_root.is_empty() {
        // Keep the center clip on unmasked bones. The first layer starts
        // with unit weight inside the mask, then use cumulative weights.
        let mut sum = 0.;
        let mut layers = Vec::new();
        for (clip, w) in clips {
            sum += w;
            layers.push(studio_ui::SpaceLayer {
                clip: clip.into(),
                time: mesh.animation_duration(clip) * phase,
                weight: w / sum,
                looping: true,
                mode: "override".into(),
                root_node: space.mask_root.clone(),
            });
        }
        return Some(SpaceMix {
            center: space.center.clone(),
            base_length: period,
            base_time: phase * period,
            x: input[0],
            y: input[1],
            layers: layers.into(),
            ..Default::default()
        });
    }
    let mut out = SpaceMix {
        center: first.into(),
        base_length: mesh.animation_duration(first),
        x: input[0],
        y: input[1],
        ..Default::default()
    };
    out.base_time = phase * out.base_length;
    let mut layers = vec![];
    for (i, &(clip, w)) in clips.iter().enumerate().skip(1) {
        total += w;
        let weight = w / total;
        let duration = mesh.animation_duration(clip);
        if i == 1 {
            out.side = clip.into();
            out.side_length = duration;
            out.side_time = duration * phase;
            out.side_weight = weight;
        } else {
            layers.push(studio_ui::SpaceLayer {
                clip: clip.into(),
                time: duration * phase,
                weight,
                looping: true,
                mode: "blend".into(),
                root_node: String::new(),
            });
        }
    }
    out.layers = layers.into();
    Some(out)
}
struct PoseIndex {
    library: xrack_game::motion::MotionMatching,
    db: xrack_game::motion::PoseDatabase<6>,
    last: String,
    tick: u64,
    phase: f64,
    time: f64,
}
#[derive(Default)]
pub(crate) struct Grids(
    std::collections::BTreeMap<u32, Triangulation>,
    std::collections::BTreeMap<u32, PoseIndex>,
);

pub(crate) fn playback(
    grids: &mut Grids,
    id: u32,
    mesh: &MeshAsset3D,
    world: &xrack_ecs::World,
    e: xrack_ecs::Entity,
    clock: xrack_game::FixedTime,
    seconds: f64,
) -> Option<SpaceMix> {
    let player = world.get::<Player>(e)?;
    let states = world.get::<StateBlends>(e);
    let global = world.get::<BlendSpace>(e);
    let moving = matches!(player.state, Pose::Idle | Pose::Travel);
    if moving && let Some(root) = world.get::<xrack_game::motion::RootMotion>(e) {
        return Some(SpaceMix {
            center: root.clip.clone(),
            base_time: f64::from(root.cursor_ms) / 1000.,
            ..Default::default()
        });
    }
    if moving
        && states.and_then(|s| s.get(player.node)).is_none()
        && let Some(lib) = world.get::<xrack_game::motion::MotionMatching>(e)
    {
        let g = world.get::<GlobalTransform>(e)?;
        let a = g.current.origin();
        let b = g.sample(clock.tick, 0.).origin();
        let dt = clock.delta.as_secs_f64();
        let (x, z) = ((a.x - b.x) / dt, (a.z - b.z) / dt);
        let (s, c) = world
            .get::<play::Appearance>(e)
            .map_or(0., |v| f64::from(v.yaw))
            .to_radians()
            .sin_cos();
        let speed = x.hypot(z);
        if !grids
            .1
            .get(&id)
            .is_some_and(|p| p.library == *lib && p.tick <= clock.tick)
        {
            grids.1.insert(
                id,
                PoseIndex {
                    db: lib.database().ok()?,
                    library: lib.clone(),
                    last: String::new(),
                    tick: clock.tick,
                    phase: 0.,
                    time: 0.,
                },
            );
        }
        let index = grids.1.get_mut(&id)?;
        if index.last.is_empty() || index.tick != clock.tick {
            let theta = index.phase * std::f64::consts::TAU;
            let desired = [
                speed,
                speed,
                c * x - s * z,
                c * z + s * x,
                theta.sin(),
                theta.cos(),
            ];
            let (target, _) = index.db.find(
                desired,
                [1., 0.65, 0.18, 0.18, 0.22, 0.22],
                0,
                &index.last,
                0.15,
            )?;
            let period = mesh.animation_duration(&target.clip).max(0.001);
            let old = index.time + clock.tick.saturating_sub(index.tick) as f64 * dt;
            let time = if index.last == target.clip
                && (old.rem_euclid(period) - target.time).abs() < period * 0.1
            {
                old.rem_euclid(period)
            } else {
                target.time
            };
            index.phase = (time + dt).rem_euclid(period) / period;
            index.last.clone_from(&target.clip);
            index.tick = clock.tick;
            index.time = time;
        }
        return Some(SpaceMix {
            center: index.last.clone(),
            base_time: index.time,
            ..Default::default()
        });
    }
    let lookup = |node, pose| {
        states
            .and_then(|s| s.get(node))
            .or_else(|| global.filter(|_| matches!(pose, Pose::Travel | Pose::Idle)))
    };
    let current = lookup(player.node, player.state);
    let previous = player
        .previous
        .and_then(|pose| lookup(player.prior_node, pose));
    if current.is_none() && previous.is_none() {
        return None;
    }
    let g = world.get::<GlobalTransform>(e)?;
    let now = g.current.origin();
    let old = g.sample(clock.tick, 0.).origin();
    let dt = clock.delta.as_secs_f64();
    let velocity = [(now.x - old.x) / dt, (old.z - now.z) / dt];
    let mut sample_space = |space: &BlendSpace, seconds: f64| -> Option<SpaceMix> {
        if !space.tree.is_empty() {
            return tree_mix(mesh, space, space.input(velocity), Some(seconds));
        }
        let sample = if space.points.is_empty() {
            space.sample(velocity)
        } else {
            if !grids.0.get(&id).is_some_and(|g| g.matches(&space.points)) {
                grids
                    .0
                    .insert(id, Triangulation::build(&space.points).ok()?);
            }
            grids
                .0
                .get(&id)?
                .sample(&space.points, space.input(velocity))?
        };
        Some(mix(mesh, sample, seconds, &space.center))
    };
    let graph = world.get::<MotionGraph>(e);
    let clips = player.sample_graph(world.get::<Animator>(e)?, graph, clock.delta);
    let timed = |node, time| {
        if states.is_some_and(|s| s.get(node).is_some()) {
            time
        } else {
            seconds
        }
    };
    if clips.target.is_empty() || states.is_none() {
        return sample_space(current?, timed(player.node, clips.source_time));
    }
    let mut from = previous
        .and_then(|s| sample_space(s, timed(player.prior_node, clips.source_time)))
        .unwrap_or_else(|| SpaceMix {
            center: clips.source.into(),
            base_time: clips.source_time,
            ..Default::default()
        });
    let to = current
        .and_then(|s| sample_space(s, timed(player.node, clips.target_time)))
        .unwrap_or_else(|| SpaceMix {
            center: clips.target.into(),
            base_time: clips.target_time,
            ..Default::default()
        });
    crossfade(&mut from, to, clips.blend);
    Some(from)
}

// Fold the incoming full-body weights into the outgoing pose. A masked
// overlay only affects its subtree, so it must not dilute the base pose.
fn crossfade(from: &mut SpaceMix, to: SpaceMix, fade: f64) {
    fn layer(clip: String, time: f64, weight: f64) -> studio_ui::SpaceLayer {
        studio_ui::SpaceLayer {
            clip,
            time,
            weight,
            mode: "blend".into(),
            looping: true,
            root_node: String::new(),
        }
    }
    let mut layers = from.layers.snapshot_untracked();
    if from.vertical_weight > 0. {
        layers.push(layer(
            from.vertical.clone(),
            from.vertical_time,
            from.vertical_weight,
        ));
        from.vertical_weight = 0.;
    }
    let first = layers.len();
    layers.push(layer(to.center, to.base_time, 1.));
    if to.side_weight > 0. {
        layers.push(layer(to.side, to.side_time, to.side_weight));
    }
    if to.vertical_weight > 0. {
        layers.push(layer(to.vertical, to.vertical_time, to.vertical_weight));
    }
    layers.extend(to.layers.snapshot_untracked());
    let mut remaining = fade;
    for s in layers[first..].iter_mut().rev() {
        if !s.root_node.is_empty() {
            s.weight *= fade;
            continue;
        }
        let contribution = s.weight * remaining;
        s.weight = contribution / (1. - fade + remaining).max(f64::EPSILON);
        remaining -= contribution;
    }
    from.layers = layers.into();
}

pub(crate) fn validate_states(map: &WorldMap, id: u32) -> io::Result<()> {
    if let Some(bindings) = play::read::<StateBlends>(map, id, "StateBlends") {
        let graph = play::read::<MotionGraph>(map, id, "MotionGraph")
            .ok_or_else(|| invalid("状态混合需要动画图"))?;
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
        return Err(invalid("混合树遮罩骨骼不存在，请重新选择"));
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
        return Err(io::Error::other(format!("混合空间缺少有效片段 {name}")));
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
            data.state_label = "默认移动".into();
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
                        _ => "状态已删除".into(),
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
                .map_or_else(|| "全身".into(), |(_, name)| name);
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
                        BlendAxis::Speed => "速度".into(),
                        BlendAxis::Horizontal => "横向 X".into(),
                        BlendAxis::Vertical => "纵向 Y".into(),
                        BlendAxis::Weight => format!("固定 {}%", node.weight),
                    };
                    graph.push(studio_ui::BlendCard {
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
                            "选择左侧片段或拆分叶节点".into()
                        } else if data.tree_fixed {
                            format!("B 比重 {}%", node.weight)
                        } else {
                            format!("范围 {} … {}%", node.low, node.high)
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
                data.mix = mix;
                data.duration = data.model.animation_duration(&space.center);
                data.stats = format!(
                    "混合树   ·   {} 个节点    /    {} 个活动片段",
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
            for (i, label) in ["中心", "左移", "右移", "前进", "后退"].iter().enumerate()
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
        data.mix = mix(&data.model, p, 0., &space.center);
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
            format!("中心  {a:.0}%      横向  {x:.0}%      纵向  {y:.0}%")
        };
        data.info = match validate(space, &data.model) {
            Ok(()) if custom => "点选下方样本指定片段，拖动光标后可移动或添加。".into(),
            Ok(()) => "选择方向和片段，拖动菱形预览。".into(),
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
        let id = b.actor.ok_or_else(|| invalid("请选择对象"))?;
        let space = &mut b.space;
        match action {
            "wb-space-state" => {
                let graph = play::read::<MotionGraph>(self.doc.current(), id, "MotionGraph")
                    .ok_or_else(|| invalid("需要动画图"))?;
                let nodes = std::iter::once(0)
                    .chain(graph.graph.nodes.iter().map(|n| n.id))
                    .collect::<Vec<_>>();
                b.blend_state = nodes
                    .iter()
                    .position(|n| *n == b.blend_state)
                    .map_or(0, |i| nodes[(i + 1) % nodes.len()]);
                return Ok("已切换目标，保留当前草稿 · 点击读取载入已保存配置");
            }
            "wb-space-load" => {
                *space = load_space(self.doc.current(), id, b.blend_state);
                b.direction = 0;
                return Ok("已读取目标设置 · 未绑定状态从默认移动开始");
            }
            "wb-pick" => {
                let rows = ui.get_work_rows();
                let name = rows
                    .get(index as usize)
                    .ok_or_else(|| invalid("请选择片段"))?
                    .label
                    .clone();
                if !space.tree.is_empty() {
                    let leaf = space
                        .tree
                        .get_mut(b.direction)
                        .filter(|n| n.axis == BlendAxis::Clip)
                        .ok_or_else(|| invalid("请先选择叶节点"))?;
                    leaf.clip = name;
                    return Ok("已替换混合树片段");
                }
                if let Some(point) = space.points.get_mut(b.direction) {
                    point.clip = name;
                    return Ok("已更新采样片段");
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
                    return Err(invalid("此模型没有可用骨骼"));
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
                    .ok_or_else(|| invalid("请选择树节点"))?;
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
                    .ok_or_else(|| invalid("请选择树节点"))?;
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
                            .ok_or_else(|| invalid("缺少片段"))?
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
                    _ => return Err(invalid("当前节点不支持这个操作")),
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
                let p = draft.get_mut(next).ok_or_else(|| invalid("请选择采样点"))?;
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
                        return Err(invalid("此状态尚未绑定"));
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
                        "已将混合配置绑定到当前状态"
                    } else {
                        "已解除当前状态绑定"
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
                    return Err(invalid("此对象还没有混合空间"));
                }
                self.doc.edit(|m| {
                    m.set_components(id, data)?;
                    self.inspector.validate(m)
                })?;
                b.space = initial(self.doc.current(), id);
                b.direction = 0;
                return Ok(if action == "wb-space-apply" {
                    "已应用移动混合空间，可撤销"
                } else {
                    "已恢复 Animator 片段播放"
                });
            }
            _ => return Err(invalid("无效的混合操作")),
        }
        Ok("混合预览 · 应用后写入当前对象")
    }
}
