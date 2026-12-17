//! The preview and the running scene feed the same normalized phase and
//! cumulative weights into Model3D's crossfade and full-body blend layer.
use super::{BenchData, Editor, Entry, Inspection, Studio, WorldMap, invalid, play, row};
use std::io;
use studio_ui::SpaceMix;
use xrack_game::{
    animation::{Animator, BlendPoint, BlendSpace, Player, Pose, SpaceSample, Triangulation},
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

#[derive(Default)]
pub(crate) struct Grids(std::collections::BTreeMap<u32, Triangulation>);

pub(crate) fn playback(
    grids: &mut Grids,
    id: u32,
    mesh: &MeshAsset3D,
    world: &xrack_ecs::World,
    e: xrack_ecs::Entity,
    clock: xrack_game::FixedTime,
    seconds: f64,
) -> Option<SpaceMix> {
    let space = world.get::<BlendSpace>(e)?;
    let player = world.get::<Player>(e)?;
    if !matches!(player.state, Pose::Travel | Pose::Idle) {
        return None;
    }
    let g = world.get::<GlobalTransform>(e)?;
    let now = g.current.origin();
    let old = g.sample(clock.tick, 0.).origin();
    let dt = clock.delta.as_secs_f64();
    let velocity = [(now.x - old.x) / dt, (old.z - now.z) / dt];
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
    let names = if space.points.is_empty() {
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
        let space = &b.space;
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
            "wb-pick" => {
                let rows = ui.get_work_rows();
                let name = rows
                    .get(index as usize)
                    .ok_or_else(|| invalid("请选择片段"))?
                    .label
                    .clone();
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
            "wb-space-free" => {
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
                let [x, y] = if space.points.is_empty() {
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
