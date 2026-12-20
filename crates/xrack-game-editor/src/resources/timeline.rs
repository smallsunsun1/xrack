//! Non-destructive curve edits on imported clips. Saved channels are keyed
//! by the clip name, glTF source node and property, never a UI row index.
use super::{AssetDocument, Kind, invalid};
use crate::motion::{self, CurveStyle, Edits, Key, KeyTangent};
use std::io;
use xrack_ecs::{Fields, Inspection, Reflect};
use xrack_runtime::scene3d::{
    MeshAnimationProperty, MeshAnimationTrack, MeshAsset3D, MeshInterpolation,
};

#[derive(Clone, Copy)]
pub enum KeyEdit {
    Put {
        time: f32,
        value: [f32; 4],
    },
    Move {
        index: usize,
        time: f32,
        value: [f32; 4],
    },
    Remove(usize),
    Tangent {
        index: usize,
        axis: usize,
        slopes: Option<[f32; 2]>,
    },
    Interpolation(&'static str),
    Clear,
}
pub struct TrackView {
    pub clip: String,
    pub node: u32,
    pub channel: &'static str,
    pub count: usize,
    pub duration: f32,
    pub track: MeshAnimationTrack,
}
impl TrackView {
    pub fn key(&self, index: usize) -> io::Result<[f32; 4]> {
        let slot = if self.track.interpolation == MeshInterpolation::CubicSpline {
            index.saturating_mul(3).saturating_add(1)
        } else {
            index
        };
        self.track
            .values
            .get(slot)
            .copied()
            .ok_or_else(|| invalid("Select a keyframe"))
    }
    pub fn tangent(&self, index: usize, axis: usize) -> Option<[f32; 2]> {
        if self.track.interpolation != MeshInterpolation::CubicSpline
            || self.channel == "rotation"
            || axis >= 3
            || index >= self.track.times.len()
        {
            return None;
        }
        Some([
            self.track.values[index * 3][axis],
            self.track.values[index * 3 + 2][axis],
        ])
    }
    pub fn sample(&self, time: f32) -> io::Result<[f32; 4]> {
        self.track
            .sample_at(time)
            .ok_or_else(|| invalid("Cannot sample animation track"))
    }
}

pub fn track_view(mesh: &MeshAsset3D, clip: &str, index: usize) -> io::Result<TrackView> {
    let rig = motion::rig(mesh).ok_or_else(|| invalid("Choose an animated model"))?;
    let slot = mesh
        .animation_clip_selectors()
        .snapshot()
        .iter()
        .position(|s| s == clip)
        .ok_or_else(|| invalid("The chosen model does not contain this clip"))?;
    let curves = rig
        .clips()
        .get(slot)
        .ok_or_else(|| invalid("Clip changed"))?;
    let track = curves
        .tracks
        .get(index)
        .ok_or_else(|| invalid("Choose a valid track"))?
        .clone();
    Ok(TrackView {
        clip: clip.to_owned(),
        node: rig.nodes()[track.node].source_node,
        channel: motion::channel(track.property),
        count: curves.tracks.len(),
        duration: curves.duration(),
        track,
    })
}
fn normalized(mut v: [f32; 4], property: MeshAnimationProperty) -> io::Result<[f32; 4]> {
    if !v.iter().all(|v| v.is_finite() && v.abs() < 1e6) {
        return Err(invalid("Invalid keyframe value"));
    }
    if property == MeshAnimationProperty::Rotation {
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm < 1e-7 {
            return Err(invalid("Rotation quaternion must be nonzero"));
        }
        for n in &mut v {
            *n /= norm;
        }
    }
    if property == MeshAnimationProperty::Scale && v[..3].iter().any(|x| x.abs() < 1e-6) {
        return Err(invalid("Scale key cannot collapse an axis"));
    }
    Ok(v)
}
impl AssetDocument {
    fn edits(&self) -> io::Result<Edits> {
        if self.kind != Kind::Animation {
            return Err(invalid("Expected an animation resource"));
        }
        let fields = &self.history.current().clip_edits;
        if fields.is_empty() {
            return Ok(Edits::default());
        }
        Edits::from_fields(fields).map_err(invalid)?.unpack()
    }
    pub fn baked(&self, mesh: &MeshAsset3D) -> io::Result<MeshAsset3D> {
        let edits = self.edits()?;
        edits.bake(mesh, &edits.model)
    }
    pub fn clip_overrides(&self, model: &str) -> io::Result<Option<Fields>> {
        let mut edits = self.edits()?;
        if edits.is_empty() {
            return Ok(None);
        }
        edits.model = model.to_owned();
        Ok(Some(Inspection::collect(&edits.packed()?).stored))
    }
    pub fn key_edit(
        &mut self,
        mesh: &MeshAsset3D,
        clip: &str,
        track: usize,
        op: KeyEdit,
    ) -> io::Result<()> {
        let source = track_view(mesh, clip, track)?;
        let active = track_view(&self.baked(mesh)?, clip, track)?;
        let matches =
            |node: u32, c: &str, p: &str| node == source.node && c == clip && p == source.channel;
        let mut edits = self.edits()?;
        let mut record = |time: f32, value: Option<[f32; 4]>| -> io::Result<()> {
            if !time.is_finite() || time < 0. || time > source.duration {
                return Err(invalid("Time is outside the clip"));
            }
            edits
                .keys
                .retain(|k| !matches(k.node, &k.clip, &k.channel) || k.time != time);
            if value.is_some() || source.track.times.contains(&time) {
                let [x, y, z, w] = if let Some(v) = value {
                    normalized(v, source.track.property)?
                } else {
                    [0.; 4]
                };
                edits.keys.push(Key {
                    node: source.node,
                    channel: source.channel.into(),
                    clip: clip.into(),
                    time,
                    x,
                    y,
                    z,
                    w,
                    removed: value.is_none(),
                    generated: false,
                });
            }
            Ok(())
        };
        let instant = |i: usize| {
            active
                .track
                .times
                .get(i)
                .copied()
                .ok_or_else(|| invalid("Keyframe no longer exists"))
        };
        match op {
            KeyEdit::Put { time, value } => record(time, Some(value))?,
            KeyEdit::Move { index, time, value } => {
                let old = instant(index)?;
                if time != old && active.track.times.contains(&time) {
                    return Err(invalid("A key already exists at that time"));
                }
                if old != time {
                    record(old, None)?;
                    for tangent in &mut edits.tangents {
                        if matches(tangent.node, &tangent.clip, &tangent.channel)
                            && tangent.time == old
                        {
                            tangent.time = time;
                        }
                    }
                }
                record(time, Some(value))?;
            }
            KeyEdit::Remove(index) => {
                let time = instant(index)?;
                record(time, None)?;
                edits
                    .tangents
                    .retain(|t| !matches(t.node, &t.clip, &t.channel) || t.time != time);
            }
            KeyEdit::Tangent {
                index,
                axis,
                slopes,
            } => {
                let time = instant(index)?;
                active
                    .tangent(index, axis)
                    .ok_or_else(|| invalid("Choose a smooth translation or scale key"))?;
                edits.tangents.retain(|t| {
                    !matches(t.node, &t.clip, &t.channel)
                        || t.time != time
                        || t.axis as usize != axis
                });
                if let Some([incoming, outgoing]) = slopes {
                    edits.tangents.push(KeyTangent {
                        clip: clip.into(),
                        node: source.node,
                        channel: source.channel.into(),
                        time,
                        axis: axis as u32,
                        incoming,
                        outgoing,
                    });
                }
            }
            KeyEdit::Clear => {
                edits
                    .tangents
                    .retain(|t| !matches(t.node, &t.clip, &t.channel));
                edits.keys.retain(|k| !matches(k.node, &k.clip, &k.channel));
                edits
                    .curves
                    .retain(|m| !matches(m.node, &m.clip, &m.channel));
            }
            KeyEdit::Interpolation(mode) => {
                edits
                    .tangents
                    .retain(|t| !matches(t.node, &t.clip, &t.channel));
                edits
                    .curves
                    .retain(|m| !matches(m.node, &m.clip, &m.channel));
                edits.curves.push(CurveStyle {
                    clip: clip.into(),
                    node: source.node,
                    channel: source.channel.into(),
                    interpolation: mode.to_owned(),
                });
            }
        }
        if edits.curves.len() > xrack_ecs::MAX_LIST_ITEMS
            || edits.tangents.len() > xrack_ecs::MAX_LIST_ITEMS
        {
            return Err(invalid("Too many edited tracks"));
        }
        edits.bake(mesh, &edits.model)?;
        let stored = if edits.is_empty() {
            Fields::new()
        } else {
            Inspection::collect(&edits.packed()?).stored
        };
        self.history.transaction("Edit animation curve", |draft| {
            draft.clip_edits = stored;
            Ok::<_, io::Error>(())
        })?;
        Ok(())
    }
}
