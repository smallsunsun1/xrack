//! Per-instance, non-destructive edits. Imported channel identities survive
//! channel reordering. Never use a frame index as a persistent key.
use super::{Editor, Studio, WorldMap, invalid, play};
use std::{collections::BTreeMap, io, sync::Arc};
use xrack_ecs::{Component, Fields, Inspection, Reflect};
use xrack_runtime::scene3d::{
    AnimatedMesh, MeshAnimationProperty as Property, MeshAnimationTrack, MeshAsset, MeshAsset3D,
    MeshInterpolation,
};

pub(crate) mod controls;
mod rig;
pub(super) use rig::Controls;
pub(crate) const NAME: &str = "ClipEdits";

#[derive(Clone, Default, Reflect, Component)]
pub(crate) struct Edits {
    model: String,
    keys: Vec<Key>,
    pages: Vec<String>,
}

#[derive(Clone, Default, Reflect, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    clip: String,
    node: u32,
    channel: String,
    time: f32,
    removed: bool,
    generated: bool,
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}

fn channel(p: Property) -> &'static str {
    match p {
        Property::Translation => "translation",
        Property::Rotation => "rotation",
        Property::Scale => "scale",
    }
}

pub(super) fn rig(mesh: &MeshAsset3D) -> Option<&AnimatedMesh> {
    let mut asset = mesh.asset()?;
    loop {
        match asset {
            MeshAsset::Animated(v) => return Some(v),
            MeshAsset::Static(_) => return None,
            MeshAsset::Lods(v) => asset = v.primary(),
            MeshAsset::Variants(v) => asset = v.primary(),
        }
    }
}

impl Key {
    fn apply(&self, track: &mut MeshAnimationTrack) -> io::Result<()> {
        let cubic = track.interpolation == MeshInterpolation::CubicSpline;
        let stride = if cubic { 3 } else { 1 };
        let i = track.times.partition_point(|t| *t < self.time);
        let found = track.times.get(i) == Some(&self.time);
        let value = [self.x, self.y, self.z, self.w];
        if self.removed {
            if found {
                track.times.remove(i);
                track.values.drain(i * stride..(i + 1) * stride);
            }
        } else if found {
            track.values[i * stride + usize::from(cubic)] = value;
        } else {
            if cubic {
                return Err(invalid("三次样条仅支持修改已有关键帧，保留导入的切线"));
            }
            track.times.insert(i, self.time);
            track.values.insert(i, value);
        }
        Ok(())
    }
}

impl Edits {
    // Small hand-authored edits retain their original reflected paths.
    // Dense samples are encoded in bounded groups to keep the component
    // below the scene field limit as well as the reflected list limit.
    const PAGE: usize = 32;
    const CAPACITY: usize = Self::PAGE * xrack_ecs::MAX_LIST_ITEMS;
    fn unpack(mut self) -> io::Result<Self> {
        for page in std::mem::take(&mut self.pages) {
            if page.len() > 8192 {
                return Err(invalid("无效的关键帧数据块"));
            }
            let keys: Vec<Key> = serde_json::from_str(&page)?;
            if keys.len() > Self::PAGE || self.keys.len() + keys.len() > Self::CAPACITY {
                return Err(invalid("关键帧数据过长"));
            }
            self.keys.extend(keys);
        }
        Ok(self)
    }
    fn packed(mut self) -> io::Result<Self> {
        if self.keys.len() > Self::CAPACITY {
            return Err(invalid("动画覆盖超过分段容量"));
        }
        if self.keys.len() > Self::PAGE {
            let keys = std::mem::take(&mut self.keys);
            for group in keys.chunks(Self::PAGE) {
                let text = serde_json::to_string(group)?;
                if text.len() > 8192 {
                    return Err(invalid("关键帧数据块过长，请缩短片段名"));
                }
                self.pages.push(text);
            }
        }
        Ok(self)
    }
    pub(super) fn bake(&self, mesh: &MeshAsset3D, model: &str) -> io::Result<MeshAsset3D> {
        if !self.pages.is_empty() {
            return self.clone().unpack()?.bake(mesh, model);
        }
        if self.keys.is_empty() {
            return Ok(mesh.clone());
        }
        if self.model != model {
            return Err(invalid("动画覆盖与模型不匹配，请在动画页重置覆盖"));
        }
        let names = mesh.animation_clip_selectors().snapshot();
        let mut asset = mesh.asset().ok_or_else(|| invalid("没有模型"))?;
        let mut levels = Vec::new();
        let mut alternatives = Vec::new();
        let rig = loop {
            match asset {
                MeshAsset::Static(_) => return Err(invalid("模型缺少动画")),
                MeshAsset::Animated(rig) => break rig,
                MeshAsset::Lods(l) => {
                    levels = l
                        .levels()
                        .iter()
                        .map(|level| (level.max_size, level.meshes.to_vec()))
                        .collect();
                    asset = l.primary();
                }
                MeshAsset::Variants(v) => {
                    alternatives = v.alternatives().to_vec();
                    asset = v.primary();
                }
            }
        };
        let mut clips = rig.clips().to_vec();
        for key in &self.keys {
            let slot = names
                .iter()
                .position(|n| n == &key.clip)
                .ok_or_else(|| invalid("动画片段已变更，请重置关键帧覆盖"))?;
            if key.generated && key.channel == "rotation" {
                let node = rig
                    .nodes()
                    .iter()
                    .position(|n| n.source_node == key.node)
                    .ok_or_else(|| invalid("找不到关节"))?;
                let xrack_runtime::scene3d::MeshNodeTransform::Trs { rotation, .. } =
                    rig.nodes()[node].transform
                else {
                    return Err(invalid("矩阵节点无法生成旋转轨道"));
                };
                let tracks = &mut clips[slot].tracks;
                if !tracks
                    .iter()
                    .any(|t| t.node == node && t.property == Property::Rotation)
                {
                    let end = rig.clips()[slot].duration();
                    tracks.push(MeshAnimationTrack {
                        node,
                        property: Property::Rotation,
                        interpolation: MeshInterpolation::Linear,
                        times: vec![0., end],
                        values: vec![rotation; 2],
                    });
                }
            }
            let track = clips
                .get_mut(slot)
                .and_then(|c| {
                    c.tracks.iter_mut().find(|t| {
                        rig.nodes()[t.node].source_node == key.node
                            && channel(t.property) == key.channel
                    })
                })
                .ok_or_else(|| invalid("动画轨道已变更，请重置关键帧覆盖"))?;
            if !key.time.is_finite() || key.time < 0. || key.time > rig.clips()[slot].duration() {
                return Err(invalid("动画覆盖超出原片段时长"));
            }
            key.apply(track)?;
        }
        if clips
            .iter()
            .zip(rig.clips())
            .any(|(new, old)| new.duration() == 0. && old.duration() > 0.)
        {
            return Err(invalid("请至少保留一个时间大于零的关键帧"));
        }
        let copy = rig
            .with_clips(clips)
            .map_err(|_| invalid("无效的关键帧，轨道至少需要一个键，三次样条至少两个"))?;
        let edited = MeshAsset::Animated(Arc::new(copy))
            .with_lods(levels)
            .with_material_variants(alternatives);
        Ok(MeshAsset3D::new(edited))
    }
}

pub(crate) fn validate(map: &WorldMap, assets: &BTreeMap<String, MeshAsset3D>) -> io::Result<()> {
    crate::sequencer::validate(map, assets)?;
    for p in &map.objects {
        if map
            .scene
            .components(p.id)
            .is_some_and(|m| m.contains_key("RootMotion") || m.contains_key("MotionMatching"))
        {
            let visual = play::visual(map, p.id);
            let name = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .unwrap_or(&p.kind);
            let mesh = assets
                .get(name)
                .ok_or_else(|| invalid("根运动与动作匹配需要动画模型"))?;
            let check = |clip: &str, ms: u32| {
                if ms == 0 || (mesh.animation_duration(clip) * 1000. - f64::from(ms)).abs() > 1. {
                    Err(invalid("动作片段已移除或时长改变，请重新采样"))
                } else {
                    Ok(())
                }
            };
            if let Some(d) = play::read::<xrack_game::motion::RootMotion>(map, p.id, "RootMotion") {
                d.validate().map_err(invalid)?;
                check(&d.clip, d.duration_ms)?;
            }
            if let Some(lib) =
                play::read::<xrack_game::motion::MotionMatching>(map, p.id, "MotionMatching")
            {
                lib.database().map_err(invalid)?;
                for g in lib.clips {
                    check(&g.clip, g.duration_ms)?;
                }
            }
        }
        if let Some(profile) =
            play::read::<xrack_game::motion::ControlRig>(map, p.id, controls::COMPONENT)
        {
            let visual = play::visual(map, p.id);
            let name = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .unwrap_or(&p.kind);
            let model = assets
                .get(name)
                .ok_or_else(|| invalid("控制器需要骨骼模型"))?;
            controls::validate(map, &profile, model)
                .map_err(|e| io::Error::other(format!("#{} · {name} · {e}", p.id)))?;
        }
        super::blend::validate_states(map, p.id)?;
        let states = play::read::<xrack_game::animation::StateBlends>(map, p.id, "StateBlends")
            .unwrap_or_default();
        for space in play::read::<xrack_game::animation::BlendSpace>(map, p.id, "BlendSpace")
            .into_iter()
            .chain(states.entries.into_iter().map(|binding| binding.space))
        {
            let visual = play::visual(map, p.id);
            let name = visual
                .as_ref()
                .and_then(|v| v.model.key())
                .unwrap_or(&p.kind);
            super::blend::validate(
                &space,
                assets
                    .get(name)
                    .ok_or_else(|| invalid("混合空间需要动画模型"))?,
            )?;
        }
        if !map
            .scene
            .components(p.id)
            .is_some_and(|m| m.contains_key(NAME) || m.contains_key(super::transfer::NAME))
        {
            continue;
        }
        let edits = play::read::<Edits>(map, p.id, NAME).unwrap_or_default();
        let visual = play::visual(map, p.id);
        let name = visual
            .as_ref()
            .and_then(|v| v.model.key())
            .unwrap_or(&p.kind);
        let asset = super::transfer::base(map, p.id, name, assets)?;
        edits
            .bake(&asset, name)
            .map_err(|e| io::Error::other(format!("#{} · {name} · {e}", p.id)))?;
    }
    Ok(())
}

// Only the presentation copy is held in place. Releasing the motor recovers
// the source curve including every hand-authored edit.
fn in_place(mesh: &MeshAsset3D, clip: &str, name: &str) -> Option<MeshAsset3D> {
    let rig = rig(mesh)?;
    let slot = mesh
        .animation_clip_selectors()
        .snapshot()
        .iter()
        .position(|c| c == clip)?;
    let track =
        rig.clips().get(slot)?.tracks.iter().find(|t| {
            t.property == Property::Translation && rig.nodes()[t.node].parent.is_none()
        })?;
    let first = track.sample_at(0.)?;
    let mut local = Edits {
        model: name.to_owned(),
        ..Default::default()
    };
    for &time in &track.times {
        let v = track.sample_at(time)?;
        local.keys.push(Key {
            clip: clip.to_owned(),
            channel: "translation".into(),
            node: rig.nodes()[track.node].source_node,
            time,
            x: first[0],
            y: v[1],
            z: first[2],
            w: v[3],
            ..Default::default()
        });
    }
    local.bake(mesh, name).ok()
}
struct Cached {
    drive: Option<Fields>,
    name: String,
    fields: Option<Fields>,
    mapping: Option<Fields>,
    input: Option<MeshAsset3D>,
    source: MeshAsset3D,
    edited: MeshAsset3D,
}
#[derive(Default)]
pub(crate) struct Cache(BTreeMap<u32, Cached>);
impl Cache {
    pub(crate) fn model(
        &mut self,
        map: &WorldMap,
        id: u32,
        name: &str,
        base: &MeshAsset3D,
        assets: &BTreeMap<String, MeshAsset3D>,
    ) -> MeshAsset3D {
        let data = map.scene.components(id).and_then(|m| m.get(NAME));
        let mapping = map
            .scene
            .components(id)
            .and_then(|m| m.get(super::transfer::NAME));
        let input = mapping
            .and_then(|m| m.get("source"))
            .and_then(|k| assets.get(k));
        let drive = map.scene.components(id).and_then(|m| m.get("RootMotion"));
        if data.is_none() && mapping.is_none() && drive.is_none() {
            self.0.remove(&id);
            return base.clone();
        };
        if let Some(c) = self.0.get(&id)
            && c.name == name
            && c.source == *base
            && c.drive.as_ref() == drive
            && c.fields.as_ref() == data
            && c.mapping.as_ref() == mapping
            && c.input.as_ref() == input
        {
            return c.edited.clone();
        }
        let mapped = super::transfer::base(map, id, name, assets).unwrap_or_else(|_| base.clone());
        let model = play::read::<Edits>(map, id, NAME)
            .and_then(|e| e.bake(&mapped, name).ok())
            .unwrap_or(mapped);
        let model = drive
            .and_then(|f| f.get("clip"))
            .and_then(|clip| in_place(&model, clip, name))
            .unwrap_or(model);
        self.0.insert(
            id,
            Cached {
                drive: drive.cloned(),
                name: name.into(),
                fields: data.cloned(),
                mapping: mapping.cloned(),
                input: input.cloned(),
                source: base.clone(),
                edited: model.clone(),
            },
        );
        model
    }
}

impl Editor {
    pub(super) fn edit_key(&mut self, ui: &mut Studio, id: u32, action: &str) -> io::Result<()> {
        let map = self.doc.current();
        let data = ui.get_work_data();
        let mut components = map.scene.components(id).cloned().unwrap_or_default();
        if action == "wb-key-reset" {
            if components.remove(NAME).is_none() {
                return Err(invalid("没有可重置的关键帧"));
            }
        } else {
            let base = &super::transfer::base(map, id, &data.asset_name, &self.assets)?;
            let mut edits = play::read::<Edits>(map, id, NAME)
                .unwrap_or_default()
                .unpack()?;
            if !edits.keys.is_empty() && edits.model != data.asset_name {
                return Err(invalid("对象已更换模型，请先重置原模型的关键帧覆盖"));
            }
            edits.model.clone_from(&data.asset_name);
            let mesh = edits.bake(base, &data.asset_name)?;
            let original = rig(base).ok_or_else(|| invalid("请选择动画模型"))?;
            let rig = rig(&mesh).ok_or_else(|| invalid("请选择动画模型"))?;
            let t = rig
                .clips()
                .get(self.bench.clip)
                .and_then(|c| c.tracks.get(self.bench.channel))
                .ok_or_else(|| invalid("请选择变换轨道"))?;
            let requested = ui.get_work_seconds() as f32;
            if !requested.is_finite() || requested < 0. || requested > data.duration as f32 {
                return Err(invalid("时间超出片段范围"));
            }
            let nearest = t
                .times
                .iter()
                .copied()
                .min_by(|a, b| (a - requested).abs().total_cmp(&(b - requested).abs()));
            let snap = nearest.filter(|v| (*v - requested).abs() <= 0.0005);
            let time = snap.unwrap_or(requested);
            let removed = action == "wb-key-delete";
            if removed && snap.is_none() {
                return Err(invalid("游标处没有键，请用前后键按钮定位"));
            }
            let mut value = t
                .sample_at(time)
                .ok_or_else(|| invalid("无法采样当前轨道"))?;
            let text = ui.get_work_text();
            if !removed && !text.trim().is_empty() {
                let n = text
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|n| n.is_finite() && n.abs() <= 1e6)
                    .ok_or_else(|| invalid("请输入有限数值"))?;
                *value
                    .get_mut(data.axis as usize)
                    .ok_or_else(|| invalid("无效分量"))? = n;
            }
            if t.property == Property::Rotation && !removed {
                let norm = value.iter().map(|x| x * x).sum::<f32>().sqrt();
                if norm < 1e-6 || !norm.is_finite() {
                    return Err(invalid("旋转不能为零四元数"));
                }
                value = value.map(|v| v / norm);
            }
            let node = rig.nodes()[t.node].source_node;
            let property = channel(t.property);
            edits.keys.retain(|k| {
                !(k.node == node && k.clip == data.clip && k.channel == property && k.time == time)
            });
            let [x, y, z, w] = value;
            // Removing a newly inserted key frees its slot. Only imported
            // keys need a tombstone to mask them on subsequent re-imports.
            let source = original.clips()[self.bench.clip]
                .tracks
                .iter()
                .find(|s| s.node == t.node && s.property == t.property);
            if !removed
                || source.is_some_and(|s| s.times.contains(&time))
                || source.is_none()
                    && (time == 0. || time == original.clips()[self.bench.clip].duration())
            {
                if edits.keys.len() >= Edits::CAPACITY {
                    return Err(invalid("动画覆盖已达到单对象的 64 键上限"));
                }
                edits.keys.push(Key {
                    clip: data.clip,
                    node,
                    channel: property.into(),
                    time,
                    removed,
                    generated: source.is_none(),
                    x,
                    y,
                    z,
                    w,
                });
            }
            if edits.keys.is_empty() {
                components.remove(NAME);
            } else {
                edits.bake(base, &data.asset_name)?;
                components.insert(NAME.into(), Inspection::collect(&edits.packed()?).stored);
            }
        }
        self.doc.edit(|m| {
            m.set_components(id, components)?;
            self.inspector.validate(m)
        })?;
        ui.set_work_text(String::new());
        Ok(())
    }
}
