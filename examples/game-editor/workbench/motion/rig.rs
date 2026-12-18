//! Each drag samples the committed clip, including earlier authored keys.
//! Commit all solved joint rotations together, even for multi-link chains.
use super::{Editor, Edits, Inspection, Key, NAME, Property, Studio, invalid, io, play, rig};
use xrack_game::motion::{JointFrame, solve_chain};
use xrack_runtime::{
    Quaternion3D as Q,
    scene3d::{MeshAsset3D, Vector3D as V},
};

#[derive(Clone)]
pub(crate) struct Controls {
    pub node: Option<usize>,
    pub mode: i64,
    pub axis: usize,
    pub links: usize,
    pub flip: bool,
    pub source: Option<u32>,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            node: None,
            mode: 0,
            axis: 2,
            links: 2,
            flip: false,
            source: None,
        }
    }
}

pub(super) fn frame(
    mesh: &MeshAsset3D,
    clip: &str,
    time: f64,
    source: u32,
) -> io::Result<JointFrame> {
    let n = mesh.animation_node(clip, time, &format!("#{source}"));
    if !n.valid() {
        return Err(invalid("骨骼节点已移除"));
    }
    from_axes(n.origin, [n.axis_x, n.axis_y, n.axis_z])
}
pub(super) fn from_axes(
    origin: xrack_runtime::Point3D,
    [x, y, z]: [V; 3],
) -> io::Result<JointFrame> {
    let length = |v: V| v.x.hypot(v.y).hypot(v.z);
    let dot = |a: V, b: V| a.x * b.x + a.y * b.y + a.z * b.z;
    let s = length(x);
    let cross = V::new(
        x.y * y.z - x.z * y.y,
        x.z * y.x - x.x * y.z,
        x.x * y.y - x.y * y.x,
    );
    if s < 1e-6
        || dot(cross, z) <= 0.
        || [y, z].iter().any(|&v| (length(v) - s).abs() > s * 1e-4)
        || [dot(x, y), dot(y, z), dot(x, z)]
            .iter()
            .any(|v| v.abs() > s * s * 1e-4)
    {
        return Err(invalid("骨骼操纵需要正向、等比缩放的关节链"));
    }
    Ok(JointFrame {
        origin: [origin.x, origin.y, origin.z],
        rotation: Q::look_rotation(V::new(-z.x, -z.y, -z.z), y),
    })
}

impl Editor {
    pub(crate) fn pose_drag(
        &mut self,
        ui: &mut Studio,
        id: u32,
        [dx, dy]: [f64; 2],
        commit: bool,
    ) -> io::Result<&'static str> {
        if !dx.is_finite() || !dy.is_finite() {
            return Err(invalid("无效拖动位置"));
        }
        if dx.hypot(dy) < 1. {
            self.publish_work(ui)?;
            return Ok("拖动预览区调整已选关节");
        }
        let b = &self.bench;
        let ctrl = &b.rig;
        let mut data = ui.get_work_data();
        let name = &data.asset_name;
        let base = &crate::workbench::transfer::base(self.doc.current(), id, name, &self.assets)?;
        let mut edits = play::read::<Edits>(self.doc.current(), id, NAME)
            .unwrap_or_default()
            .unpack()?;
        if !edits.keys.is_empty() && edits.model != *name {
            return Err(invalid("动画模型已变化"));
        }
        edits.model.clone_from(name);
        let mesh = edits.bake(base, name)?;
        let skeleton = rig(&mesh).ok_or_else(|| invalid("模型没有骨骼"))?;
        let original = rig(base).ok_or_else(|| invalid("模型没有骨骼"))?;
        let channels = skeleton
            .clips()
            .get(b.clip)
            .ok_or_else(|| invalid("找不到片段"))?;
        let time = ui.get_work_seconds();
        if !time.is_finite() || time < 0. || time > data.duration {
            return Err(invalid("游标超出片段"));
        }
        let tip = ctrl
            .node
            .or_else(|| {
                ui.get_work_bones()
                    .iter()
                    .find(|m| m.selected)
                    .map(|m| m.node as usize)
            })
            .ok_or_else(|| invalid("请先点击预览中的骨骼节点"))?;
        let nodes = skeleton.nodes();
        if tip >= nodes.len()
            || !skeleton
                .skins()
                .iter()
                .any(|s| s.joints.iter().any(|j| j.node == tip))
        {
            return Err(invalid("骨架已变更，请重新选择关节"));
        }
        let sample = |i: usize| frame(&mesh, &data.clip, time, nodes[i].source_node);
        let mut chain = vec![tip];
        if ctrl.mode == 2 {
            let mut index = tip;
            for _ in 0..ctrl.links {
                index = nodes[index]
                    .parent
                    .ok_or_else(|| invalid("上级关节不足，请选择末端关节或缩短链长"))?;
                chain.push(index);
            }
            chain.reverse();
        }
        let parent = nodes[chain[0]]
            .parent
            .map(sample)
            .transpose()?
            .map_or(Q::IDENTITY, |f| f.rotation);
        let (rotations, error) = match ctrl.mode {
            1 => {
                let current = sample(tip)?.rotation.then(parent.inverse());
                let axis = [V::new(1., 0., 0.), V::new(0., 1., 0.), V::new(0., 0., 1.)][ctrl.axis];
                (vec![Q::from_axis_angle(axis, dx - dy).then(current)], 0.)
            }
            2 => {
                let joints = chain
                    .iter()
                    .copied()
                    .map(sample)
                    .collect::<io::Result<Vec<_>>>()?;
                let (s, c) = ui.get_work_yaw().sin_cos();
                let k = 3.5 / (296. * data.k);
                let right = [c, 0., -s];
                let up = [-1.9 * s, 5., -1.9 * c].map(|v| v / 28.61_f64.sqrt());
                let target = std::array::from_fn(|i| {
                    joints[ctrl.links].origin[i] + k * (dx * right[i] - dy * up[i])
                });
                let pole = std::array::from_fn(|i| {
                    joints[0].origin[i] + up[i] * if ctrl.flip { -1. } else { 1. }
                });
                solve_chain(&joints, parent, target, pole)
                    .ok_or_else(|| invalid("无效关节链，请检查骨长"))?
            }
            _ => return Err(invalid("请切换到 FK 或 IK")),
        };
        for (&i, q) in chain.iter().zip(rotations) {
            let node = nodes[i].source_node;
            let track = |t: &xrack_runtime::scene3d::MeshAnimationTrack| {
                t.node == i && t.property == Property::Rotation
            };
            let generated = !original.clips()[b.clip].tracks.iter().any(track);
            let t = time as f32;
            let time = channels
                .tracks
                .iter()
                .find(|t| track(t))
                .and_then(|r| r.times.iter().copied().find(|v| (*v - t).abs() < 0.0005))
                .unwrap_or(t);
            edits.keys.retain(|k| {
                !(k.node == node
                    && k.channel == "rotation"
                    && k.clip == data.clip
                    && k.time == time)
            });
            let [x, y, z, w] = q.components().map(|n| n as f32);
            edits.keys.push(Key {
                node,
                clip: data.clip.clone(),
                time,
                channel: "rotation".into(),
                generated,
                removed: false,
                x,
                y,
                z,
                w,
            });
        }
        if edits.keys.len() > Edits::CAPACITY {
            return Err(invalid("此姿态超过当前对象的关键帧上限"));
        }
        data.model = edits.bake(base, name)?;
        if !commit {
            ui.set_work_data(data);
            return Ok(if error > 0.001 {
                "目标超过可达范围，已保留骨长"
            } else {
                "姿态预览 · 松开写入，拖出预览区取消"
            });
        }
        let mut components = self
            .doc
            .current()
            .scene
            .components(id)
            .cloned()
            .unwrap_or_default();
        components.insert(NAME.into(), Inspection::collect(&edits.packed()?).stored);
        self.doc.edit(|m| {
            m.set_components(id, components)?;
            self.inspector.validate(m)
        })?;
        if let Some(channel) = rig(&data.model)
            .and_then(|r| r.clips().get(b.clip))
            .and_then(|c| {
                c.tracks
                    .iter()
                    .position(|t| t.node == chain[0] && t.property == Property::Rotation)
            })
        {
            self.bench.channel = channel;
            self.bench.axis = None;
        }
        self.bench.rig.node = Some(tip);
        ui.set_work_text(String::new());
        self.publish_work(ui)?;
        Ok(if error > 0.001 {
            "已写入可达姿态，保留原骨长"
        } else {
            "已写入关节旋转，可一次撤销"
        })
    }
}
