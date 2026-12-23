//! Per-instance, non-destructive edits. Imported channel identities survive
//! channel reordering. Never use a frame index as a persistent key.
use super::{WorldMap, invalid, play};
pub mod blend;
pub mod compose;
pub mod constraints;
pub mod library;
use std::{collections::BTreeMap, io, sync::Arc};
use xrack_ecs::{Component, Fields, Reflect};
use xrack_runtime::scene3d::{
    AnimatedMesh, MeshAnimationProperty as Property, MeshAnimationTrack, MeshAsset, MeshAsset3D,
    MeshInterpolation,
};

pub const NAME: &str = "ClipEdits";

#[derive(Clone, Default, Reflect, Component)]
pub struct Edits {
    pub model: String,
    pub keys: Vec<Key>,
    pub pages: Vec<String>,
    pub curves: Vec<CurveStyle>,
    pub tangents: Vec<KeyTangent>,
}

#[derive(Clone, Default, Reflect, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub clip: String,
    pub node: u32,
    pub channel: String,
    pub time: f32,
    pub removed: bool,
    pub generated: bool,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

#[derive(Clone, Default, Reflect)]
pub struct CurveStyle {
    pub clip: String,
    pub node: u32,
    pub channel: String,
    pub interpolation: String,
}

/// Signed derivatives in property units per second, per axis.
#[derive(Clone, Default, Reflect)]
pub struct KeyTangent {
    pub clip: String,
    pub node: u32,
    pub channel: String,
    pub time: f32,
    pub axis: u32,
    pub incoming: f32,
    pub outgoing: f32,
}
fn find_track_mut<'a>(
    clips: &'a mut [xrack_runtime::scene3d::MeshAnimationClip],
    names: &[String],
    rig: &AnimatedMesh,
    clip: &str,
    node: u32,
    property: &str,
) -> io::Result<(usize, &'a mut MeshAnimationTrack)> {
    let slot = names
        .iter()
        .position(|s| s == clip)
        .ok_or_else(|| invalid("Animation clip changed"))?;
    let track = clips
        .get_mut(slot)
        .and_then(|c| {
            c.tracks.iter_mut().find(|t| {
                rig.nodes()[t.node].source_node == node && channel(t.property) == property
            })
        })
        .ok_or_else(|| invalid("Animation channel changed"))?;
    Ok((slot, track))
}
fn change_interpolation(track: &mut MeshAnimationTrack, name: &str) -> io::Result<()> {
    use MeshInterpolation::*;
    // Preserve the imported tangents until an explicit interpolation edit.
    if track.interpolation == CubicSpline {
        track.values = track
            .values
            .as_chunks::<3>()
            .0
            .iter()
            .map(|s| s[1])
            .collect();
    }
    track.interpolation = match name {
        "step" => Step,
        "linear" => Linear,
        "smooth" => {
            if track.times.len() < 2 {
                return Err(invalid("Smooth curves require at least two keys"));
            }
            let mut samples = Vec::with_capacity(track.values.len() * 3);
            for (i, value) in track.values.iter().enumerate() {
                let slope = if i == 0
                    || i + 1 == track.values.len()
                    || track.property == Property::Rotation
                {
                    [0.; 4]
                } else {
                    let dt = track.times[i + 1] - track.times[i - 1];
                    std::array::from_fn(|axis| {
                        (track.values[i + 1][axis] - track.values[i - 1][axis]) / dt
                    })
                };
                samples.extend([slope, *value, slope]);
            }
            track.values = samples;
            CubicSpline
        }
        _ => return Err(invalid("Unknown interpolation mode")),
    };
    Ok(())
}

pub fn channel(p: Property) -> &'static str {
    match p {
        Property::Translation => "translation",
        Property::Rotation => "rotation",
        Property::Scale => "scale",
    }
}

pub fn rig(mesh: &MeshAsset3D) -> Option<&AnimatedMesh> {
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
                return Err(invalid(
                    "Cubic splines only allow edits to existing keys. Keep imported tangents",
                ));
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
    pub const PAGE: usize = 32;
    pub const CAPACITY: usize = Self::PAGE * xrack_ecs::MAX_LIST_ITEMS;
    pub fn unpack(mut self) -> io::Result<Self> {
        for page in std::mem::take(&mut self.pages) {
            if page.len() > 8192 {
                return Err(invalid("Invalid keyframe block"));
            }
            let keys: Vec<Key> = serde_json::from_str(&page)?;
            if keys.len() > Self::PAGE || self.keys.len() + keys.len() > Self::CAPACITY {
                return Err(invalid("Keyframe data too long"));
            }
            self.keys.extend(keys);
        }
        Ok(self)
    }
    pub fn packed(mut self) -> io::Result<Self> {
        if self.keys.len() > Self::CAPACITY {
            return Err(invalid("Too many animation overrides"));
        }
        if self.keys.len() > Self::PAGE {
            let keys = std::mem::take(&mut self.keys);
            for group in keys.chunks(Self::PAGE) {
                let text = serde_json::to_string(group)?;
                if text.len() > 8192 {
                    return Err(invalid("Keyframe block too long, Shorten clip name"));
                }
                self.pages.push(text);
            }
        }
        Ok(self)
    }
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
            && self.pages.is_empty()
            && self.curves.is_empty()
            && self.tangents.is_empty()
    }
    pub fn bake(&self, mesh: &MeshAsset3D, model: &str) -> io::Result<MeshAsset3D> {
        if !self.pages.is_empty() {
            return self.clone().unpack()?.bake(mesh, model);
        }
        if self.is_empty() {
            return Ok(mesh.clone());
        }
        if self.model != model {
            return Err(invalid(
                "Animation overrides do not match model. Reset overrides under Animation",
            ));
        }
        let names = mesh.animation_clip_selectors().snapshot();
        let mut asset = mesh.asset().ok_or_else(|| invalid("No models"))?;
        let mut levels = Vec::new();
        let mut alternatives = Vec::new();
        let rig = loop {
            match asset {
                MeshAsset::Static(_) => return Err(invalid("No animation")),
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
        for mode in &self.curves {
            let (_, track) = find_track_mut(
                &mut clips,
                &names,
                rig,
                &mode.clip,
                mode.node,
                &mode.channel,
            )?;
            change_interpolation(track, "linear")?;
        }
        for key in &self.keys {
            let slot = names
                .iter()
                .position(|n| n == &key.clip)
                .ok_or_else(|| invalid("Animation clip changed. Reset keyframe overrides"))?;
            if key.generated && key.channel == "rotation" {
                let node = rig
                    .nodes()
                    .iter()
                    .position(|n| n.source_node == key.node)
                    .ok_or_else(|| invalid("Joint not found"))?;
                let xrack_runtime::scene3d::MeshNodeTransform::Trs { rotation, .. } =
                    rig.nodes()[node].transform
                else {
                    return Err(invalid("Matrix nodes cannot generate rotation tracks"));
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
                .ok_or_else(|| invalid("Animation track changed. Reset keyframe overrides"))?;
            if !key.time.is_finite() || key.time < 0. || key.time > rig.clips()[slot].duration() {
                return Err(invalid("Override extends beyond clip"));
            }
            key.apply(track)?;
        }
        for mode in &self.curves {
            let (_, track) = find_track_mut(
                &mut clips,
                &names,
                rig,
                &mode.clip,
                mode.node,
                &mode.channel,
            )?;
            change_interpolation(track, &mode.interpolation)?;
        }
        for tangent in &self.tangents {
            let (_, track) = find_track_mut(
                &mut clips,
                &names,
                rig,
                &tangent.clip,
                tangent.node,
                &tangent.channel,
            )?;
            if track.interpolation != MeshInterpolation::CubicSpline
                || track.property == Property::Rotation
                || tangent.axis >= 3
                || !tangent.incoming.is_finite()
                || !tangent.outgoing.is_finite()
            {
                return Err(invalid(
                    "Tangents require a smooth translation or scale channel",
                ));
            }
            let index = track
                .times
                .iter()
                .position(|t| *t == tangent.time)
                .ok_or_else(|| invalid("Tangent no longer has a matching keyframe"))?;
            track.values[index * 3][tangent.axis as usize] = tangent.incoming;
            track.values[index * 3 + 2][tangent.axis as usize] = tangent.outgoing;
        }
        if clips
            .iter()
            .zip(rig.clips())
            .any(|(new, old)| new.duration() == 0. && old.duration() > 0.)
        {
            return Err(invalid("Keep at least one keyframe after time zero"));
        }
        let copy = rig
            .with_clips(clips)
            .map_err(|_| invalid("Keep at least one key per track or two for cubic splines."))?;
        let edited = MeshAsset::Animated(Arc::new(copy))
            .with_lods(levels)
            .with_material_variants(alternatives);
        Ok(MeshAsset3D::new(edited))
    }
}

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
pub struct Cache(BTreeMap<u32, Cached>);
impl Cache {
    pub fn model(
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
