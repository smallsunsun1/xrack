//! Project world-space ground under an animated foot and map the solved
//! local rotations back to the existing Model3D node override format.
use super::{
    Editor, Edits, Inspection, Key, NAME, Property, Studio, WorldMap, invalid, io, play, rig,
};
use std::collections::{BTreeMap, BTreeSet};
use xrack_game::motion::{
    ContactGoal, ControlRig, Effector, RotationDriver, RotationLimit, clamp_rotation, solve_body,
};
use xrack_runtime::{
    Quaternion3D as Q,
    scene3d::{
        MeshAnimationBlend, MeshAnimationLayer, MeshAsset3D, MeshNodeTransform, MeshPlayback,
        Vector3D as V,
    },
};
pub(crate) const COMPONENT: &str = "ControlRig";

pub(crate) struct Space<'a> {
    pub map: &'a WorldMap,
    pub origin: [f64; 3],
    pub rotation: Q,
    pub scale: f64,
}
impl Space<'_> {
    fn contact(&self, point: [f64; 3], offset: i32) -> [f64; 3] {
        let [x, y, z] = self.origin;
        let d = self.rotation.rotate(V::new(
            point[0] * self.scale,
            point[1] * self.scale,
            point[2] * self.scale,
        ));
        let ground = self.map.scene.terrain.as_ref().map_or(0., |terrain| {
            let (width, depth, k) = crate::dimensions(self.map);
            let [nx, nz] = terrain.size().map(|n| n as f64 * terrain.spacing());
            terrain.elevation([(x + d.x) * k * nx / width, (z + d.z) * k * nz / depth])
        });
        let local =
            self.rotation
                .inverse()
                .rotate(V::new(d.x, ground + f64::from(offset) * 0.01 - y, d.z));
        [local.x, local.y, local.z].map(|v| v / self.scale)
    }
}
struct Solution {
    local: BTreeMap<u32, Q>,
    residual: f64,
}
fn solve(
    profile: &ControlRig,
    mesh: &MeshAsset3D,
    motion: &MeshAnimationBlend,
    space: &Space<'_>,
) -> io::Result<Solution> {
    let skel = rig(mesh).ok_or_else(|| invalid("控制器需要骨骼模型"))?;
    let index = |key: u32| {
        skel.nodes()
            .iter()
            .position(|n| n.source_node == key)
            .ok_or_else(|| invalid("约束引用的骨骼已移除"))
    };
    let refs = profile
        .contacts
        .iter()
        .map(|f| f.node)
        .chain(profile.limits.iter().map(|l| l.node))
        .chain(profile.drivers.iter().flat_map(|d| [d.source, d.target]));
    let mut members = BTreeSet::new();
    for source in refs {
        let mut cursor = Some(index(source)?);
        while let Some(i) = cursor {
            if !members.insert(i) {
                break;
            }
            cursor = skel.nodes()[i].parent;
        }
    }
    if members.is_empty() {
        return Err(invalid("请先配置约束"));
    }
    let transforms = skel.sampled_transforms(motion);
    let mut slots = BTreeMap::new();
    let mut parents = Vec::new();
    let mut frames = Vec::new();
    let mut rest = Vec::new();
    let mut keys = Vec::new();
    for i in members {
        let n = &skel.nodes()[i];
        parents.push(n.parent.map(|p| slots[&skel.nodes()[p].source_node]));
        let tr = transforms[i].ok_or_else(|| invalid("无法采样约束节点"))?;
        frames.push(super::rig::from_axes(
            tr.origin(),
            [tr.basis_x(), tr.basis_y(), tr.basis_z()],
        )?);
        let MeshNodeTransform::Trs { rotation, .. } = n.transform else {
            return Err(invalid("关节必须有 TRS 变换"));
        };
        let [x, y, z, w] = rotation.map(f64::from);
        rest.push(Q::new(x, y, z, w));
        slots.insert(n.source_node, keys.len());
        keys.push(n.source_node);
    }
    let goals = profile
        .contacts
        .iter()
        .map(|f| {
            let tip = slots[&f.node];
            Effector {
                tip,
                depth: f.links as usize,
                target: if f.ground {
                    space.contact(frames[tip].origin, f.offset_cm)
                } else {
                    f.target
                },
                weight: f64::from(f.weight) / 100.,
            }
        })
        .collect::<Vec<_>>();
    let limits = profile
        .limits
        .iter()
        .map(|l| {
            let i = slots[&l.node];
            (i, (rest[i], f64::from(l.degrees)))
        })
        .collect();
    let mut result = solve_body(&frames, &parents, &goals, &limits)
        .ok_or_else(|| invalid("无法求解，请检查链长、骨长或重复目标"))?;
    for d in profile
        .driver_order()
        .ok_or_else(|| invalid("旋转约束存在环或重复目标"))?
    {
        let a = slots[&d.source];
        let b = slots[&d.target];
        let delta = result.local[a].then(rest[a].inverse());
        let mut local = result.local[b].slerp(delta.then(rest[b]), f64::from(d.weight) / 100.);
        if let Some(&(ref_pose, degrees)) = limits.get(&b) {
            local = clamp_rotation(ref_pose, local, degrees);
        }
        result.local[b] = local;
        result.changed.insert(b);
    }
    let local = result
        .changed
        .into_iter()
        .map(|i| (keys[i], result.local[i]))
        .collect();
    Ok(Solution {
        local,
        residual: result.residual,
    })
}

pub(super) fn validate(
    map: &WorldMap,
    profile: &ControlRig,
    model: &MeshAsset3D,
) -> io::Result<()> {
    if profile.contacts.is_empty()
        && profile.drivers.is_empty()
        && profile.limits.is_empty()
        && !profile.live
    {
        return Ok(());
    }
    let motion = MeshAnimationBlend::default();
    let space = Space {
        map,
        origin: [0.; 3],
        rotation: Q::IDENTITY,
        scale: 1.,
    };
    solve(profile, model, &motion, &space).map(drop)
}

pub(crate) fn live(
    profile: &ControlRig,
    mesh: &MeshAsset3D,
    sample: &xrack_game::animation::ClipSample<'_>,
    mix: Option<&studio_ui::SpaceMix>,
    space: Space<'_>,
) -> io::Result<Vec<studio_ui::JointEdit>> {
    let play = |clip: &str, time, looping| MeshPlayback {
        clip: clip.to_string(),
        time,
        looping,
    };
    let motion = if let Some(m) = mix {
        let layer = MeshAnimationLayer::new(
            play(&m.vertical, m.vertical_time, true),
            String::new(),
            m.vertical_weight,
            "blend",
        );
        MeshAnimationBlend {
            from: play(&m.center, m.base_time, true),
            to: play(&m.side, m.side_time, true),
            weight: m.side_weight,
            layers: layer.into_iter().collect(),
            ..Default::default()
        }
    } else {
        MeshAnimationBlend {
            from: play(sample.source, sample.source_time, sample.source_loop),
            to: play(sample.target, sample.target_time, sample.target_loop),
            weight: sample.blend,
            ..Default::default()
        }
    };
    let solution = solve(profile, mesh, &motion, &space)?;
    Ok(solution
        .local
        .into_iter()
        .map(|(key, rotation)| studio_ui::JointEdit {
            node: format!("#{key}"),
            rotation,
            weight: 1.,
        })
        .collect())
}

impl Editor {
    pub(crate) fn control_action(
        &mut self,
        ui: &mut Studio,
        id: u32,
        verb: &str,
        index: i64,
    ) -> io::Result<&'static str> {
        let map = self.doc.current();
        let mut profile = play::read::<ControlRig>(map, id, COMPONENT).unwrap_or_default();
        let mut data = ui.get_work_data();
        let mut components = map.scene.components(id).cloned().unwrap_or_default();
        if verb == "wb-control-clear" {
            components.remove(COMPONENT);
            self.doc.edit(|m| m.set_components(id, components))?;
            return Ok("已移除全部控制器");
        }
        let base = &crate::workbench::transfer::base(
            self.doc.current(),
            id,
            &data.asset_name,
            &self.assets,
        )?;
        let mut edits = play::read::<Edits>(map, id, NAME).unwrap_or_default();
        let mesh = edits.bake(base, &data.asset_name)?;
        let skel = rig(&mesh).ok_or_else(|| invalid("请选择动画模型"))?;
        let time = ui.get_work_seconds();
        let key = || {
            ui.get_work_bones()
                .iter()
                .find(|m| m.selected)
                .and_then(|m| skel.nodes().get(m.node as usize))
                .map(|n| n.source_node)
                .ok_or_else(|| invalid("请点击骨骼节点"))
        };
        match verb {
            "wb-control-source" => {
                self.bench.rig.source = Some(key()?);
                return Ok("已选驱动源，再点击目标关节并连接");
            }
            "wb-control-link" => {
                let source = self
                    .bench
                    .rig
                    .source
                    .ok_or_else(|| invalid("请先指定驱动源"))?;
                let target = key()?;
                profile.drivers.retain(|d| d.target != target);
                profile.drivers.push(RotationDriver {
                    source,
                    target,
                    weight: 100,
                });
            }
            "wb-control-limit" => {
                let node = key()?;
                profile.limits.retain(|l| l.node != node);
                if index < 180 {
                    profile.limits.push(RotationLimit {
                        node,
                        degrees: index.clamp(0, 180) as u32,
                    });
                }
            }
            "wb-control-foot" | "wb-control-pin" => {
                let node = key()?;
                profile.contacts.retain(|g| g.node != node);
                let target = super::rig::frame(&mesh, &data.clip, time, node)?.origin;
                profile.contacts.push(ContactGoal {
                    node,
                    target,
                    ground: verb == "wb-control-foot",
                    links: self.bench.rig.links as u32,
                    weight: 100,
                    offset_cm: 0,
                });
            }
            "wb-control-remove" => {
                let node = key()?;
                profile.contacts.retain(|g| g.node != node);
                profile
                    .drivers
                    .retain(|g| g.target != node && g.source != node);
                profile.limits.retain(|g| g.node != node);
                if profile.contacts.is_empty()
                    && profile.drivers.is_empty()
                    && profile.limits.is_empty()
                {
                    return self.control_action(ui, id, "wb-control-clear", 0);
                }
            }
            "wb-control-live" => profile.live = !profile.live,
            "wb-control-preview" | "wb-control-bake" => {}
            _ => return Err(invalid("未知约束操作")),
        }
        let obj = map
            .objects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("对象已移除"))?;
        let [x, y, z] = play::position(map, obj);
        let a = play::appearance(map, id);
        let bounds = mesh.bounds();
        let size = bounds.size();
        let scale = 1.5 * f64::from(a.scale) * 0.01 / size.x.max(size.y).max(size.z).max(0.001);
        let rotation = Q::from_euler(V::new(a.pitch.into(), a.yaw.into(), a.roll.into()));
        let offset = rotation.rotate(V::new(
            -bounds.center().x * scale,
            0.,
            -bounds.center().z * scale,
        ));
        let motion = MeshAnimationBlend {
            from: MeshPlayback {
                clip: data.clip.clone(),
                time,
                looping: false,
            },
            ..Default::default()
        };
        let solution = solve(
            &profile,
            &mesh,
            &motion,
            &Space {
                map,
                rotation,
                scale,
                origin: [
                    x + offset.x,
                    y + offset.y - bounds.min().y * scale,
                    z + offset.z,
                ],
            },
        )?;
        if matches!(verb, "wb-control-preview" | "wb-control-bake") {
            edits.model.clone_from(&data.asset_name);
            let original = rig(base).ok_or_else(|| invalid("模型已变化"))?;
            let clip = original
                .clips()
                .get(self.bench.clip)
                .ok_or_else(|| invalid("动画已变化"))?;
            for (node, q) in solution.local {
                let t = time as f32;
                let track = clip.tracks.iter().find(|t| {
                    t.property == Property::Rotation && original.nodes()[t.node].source_node == node
                });
                let stamp = track
                    .and_then(|c| c.times.iter().copied().find(|v| (*v - t).abs() < 0.0005))
                    .unwrap_or(t);
                edits.keys.retain(|k| {
                    !(k.clip == data.clip
                        && k.node == node
                        && k.time == stamp
                        && k.channel == "rotation")
                });
                let [x, y, z, w] = q.components().map(|v| v as f32);
                edits.keys.push(Key {
                    node,
                    clip: data.clip.clone(),
                    channel: "rotation".into(),
                    time: stamp,
                    generated: track.is_none(),
                    removed: false,
                    x,
                    y,
                    z,
                    w,
                });
            }
            if edits.keys.len() > xrack_ecs::MAX_LIST_ITEMS {
                return Err(invalid("关键帧覆盖超过容量"));
            }
            data.model = edits.bake(base, &data.asset_name)?;
            if verb == "wb-control-preview" {
                ui.set_work_data(data);
                return Ok(if solution.residual > 0.01 {
                    "约束预览 · 部分目标不可达，已保留骨长"
                } else {
                    "约束预览 · 未写入关键帧"
                });
            }
            components.insert(NAME.into(), Inspection::collect(&edits).stored);
            profile.live = false;
        }
        self.inspector
            .registry()
            .attach_data(&mut components, COMPONENT)
            .map_err(io::Error::other)?;
        components.insert(COMPONENT.into(), Inspection::collect(&profile).stored);
        self.doc.edit(|m| {
            m.set_components(id, components)?;
            self.inspector.validate(m)
        })?;
        Ok(if verb == "wb-control-bake" {
            "当前姿态已写入，已关闭实时解算"
        } else {
            "已保存关节约束，可撤销"
        })
    }
}
