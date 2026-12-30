//! The playhead uses 60 Hz ticks. Art clips store integer milliseconds,
//! independent of the display, procedural simulation or game clock.
use super::*;
use art::{Ease, JointDelta, MotionKey, RigClip, Skin};

pub(super) fn swim(skin: &mut Skin) {
    let mut clip = RigClip {
        duration_ms: 1600,
        ..Default::default()
    };
    for i in 0..skin.joints.len() {
        let track = clip.joints.entry(i as u16).or_default();
        for step in 0..8 {
            let phase = std::f32::consts::TAU * step as f32 / 8. - i as f32 * 0.76;
            let value = JointDelta {
                offset: if i == 0 {
                    [0., 3.2 * phase.sin()]
                } else {
                    [0.; 2]
                },
                radians: phase.sin()
                    * if i == 0 {
                        0.012
                    } else {
                        0.058 + i as f32 * 0.024
                    },
                ..Default::default()
            };
            track.push(MotionKey {
                at_ms: step * 200,
                ease: Ease::Smooth,
                value,
            });
        }
    }
    skin.motion.active = Some("Swim".into());
    skin.motion.clips.insert("Swim".into(), clip);
}
pub(super) fn ticks(clip: &RigClip) -> u64 {
    (u64::from(clip.duration_ms) * 60).div_ceil(1000)
}
pub(super) fn cursor(clip: &RigClip, tick: u64) -> u32 {
    let t = tick.saturating_mul(1000) / 60;
    let d = u64::from(clip.duration_ms.max(1));
    (if clip.looping { t % d } else { t.min(d) }) as u32
}
fn key_at(clip: &RigClip, j: u16, tick: u64) -> MotionKey<JointDelta> {
    let at_ms = cursor(clip, tick);
    if let Some(v) = clip
        .joints
        .get(&j)
        .and_then(|keys| keys.iter().find(|v| v.at_ms == at_ms))
    {
        return *v;
    }
    MotionKey {
        at_ms,
        value: clip.joint(j, u64::from(at_ms)).unwrap_or_default(),
        ease: Ease::Smooth,
    }
}
fn remove<K: Ord, T>(tracks: &mut BTreeMap<K, Vec<MotionKey<T>>>, key: K, t: u32) -> bool {
    let Some(track) = tracks.get_mut(&key) else {
        return false;
    };
    let Ok(i) = track.binary_search_by_key(&t, |v| v.at_ms) else {
        return false;
    };
    track.remove(i);
    if track.is_empty() {
        tracks.remove(&key);
    }
    true
}

fn retime(clip: &mut RigClip, ms: u32) -> Result<()> {
    if ms == 0 {
        return Err("The clip duration must be positive".into());
    }
    let previous = u64::from(clip.duration_ms);
    let time = |old: u32| ((u64::from(old) * u64::from(ms) + previous / 2) / previous) as u32;
    for keys in clip.joints.values_mut() {
        for key in keys {
            key.at_ms = time(key.at_ms);
        }
    }
    for keys in clip.morphs.values_mut() {
        for key in keys {
            key.at_ms = time(key.at_ms);
        }
    }
    for cue in &mut clip.cues {
        cue.at_ms = time(cue.at_ms).min(ms - 1);
    }
    clip.duration_ms = ms;
    Ok(())
}
pub(super) fn modify(
    skin: &mut Skin,
    joint: usize,
    shape: &str,
    tick: u64,
    op: &str,
    text: &str,
) -> Result<()> {
    let mut bank = skin.motion.clone();
    let j = u16::try_from(joint).map_err(err)?;
    if joint >= skin.joints.len() {
        return Err("Select a joint".into());
    }
    match op {
        "motion-new" => {
            let name = (1..)
                .map(|i| format!("Clip {i}"))
                .find(|n| !bank.clips.contains_key(n))
                .ok_or("No available name")?;
            bank.active = Some(name.clone());
            bank.clips.insert(name, RigClip::default());
        }
        "motion-delete" => {
            let name = bank.active.take().ok_or("No clip selected")?;
            bank.clips.remove(&name);
            bank.active = bank.clips.keys().next().cloned();
        }
        "motion-clip" => {
            if !bank.clips.contains_key(text) {
                return Err("Clip not found".into());
            }
            bank.active = Some(text.into());
        }
        "motion-name" => {
            if text.trim().is_empty() || text.len() > 128 {
                return Err("Provide a clip name".into());
            }
            if bank.active.as_deref() == Some(text) {
                return Ok(());
            }
            if bank.clips.contains_key(text) {
                return Err("That clip already exists".into());
            }
            if let Some(old) = &bank.active {
                bank.graph.rename_clip(old, text);
            }
            let clip = bank
                .active
                .as_ref()
                .and_then(|key| bank.clips.remove(key))
                .unwrap_or_default();
            bank.clips.insert(text.to_owned(), clip);
            bank.active = Some(text.to_owned());
        }
        _ => {
            let name = bank.active.get_or_insert_with(|| "Clip 1".into());
            let clip = bank.clips.entry(name.clone()).or_default();
            let mut key = key_at(clip, j, tick);
            match op {
                "motion-duration" => retime(clip, text.parse().map_err(err)?)?,
                "motion-loop" => clip.looping = text.parse().map_err(err)?,
                "motion-drop" => {
                    if !remove(&mut clip.joints, j, key.at_ms) {
                        return Err("No joint key at this tick".into());
                    }
                }
                "motion-shape" => {
                    if !skin.shapes.iter().any(|s| s.name == shape) {
                        return Err("Sculpt the morph before keying it".into());
                    }
                    if text.is_empty() {
                        if !remove(&mut clip.morphs, shape.to_owned(), key.at_ms) {
                            return Err("No morph key at this tick".into());
                        }
                    } else {
                        let weight = fields::number(text, -4., 4.)?;
                        RigClip::put(
                            clip.morphs.entry(shape.into()).or_default(),
                            MotionKey {
                                at_ms: key.at_ms,
                                ease: key.ease,
                                value: weight,
                            },
                        );
                    }
                }
                _ => {
                    match op {
                        "motion-key" => {}
                        "motion-angle" => {
                            key.value.radians = fields::number(text, -36000., 36000.)?.to_radians()
                        }
                        "motion-offset" => {
                            key.value.offset = serde_json::from_str(text).map_err(err)?
                        }
                        "motion-scale" => {
                            key.value.scale = serde_json::from_str(text).map_err(err)?
                        }
                        "motion-ease" => {
                            key.ease = match text {
                                "Smooth" => Ease::Smooth,
                                "Hold" => Ease::Hold,
                                "Linear" => Ease::Linear,
                                _ => return Err("Choose Linear, Smooth or Hold".into()),
                            }
                        }
                        _ => return Err("Unknown rig track property".into()),
                    }
                    RigClip::put(clip.joints.entry(j).or_default(), key);
                }
            }
        }
    }
    for clip in bank.clips.values() {
        clip.validate(skin)?;
    }
    bank.graph.validate(&bank)?;
    skin.motion = bank;
    Ok(())
}

pub(super) fn properties(skin: &Skin, joint: usize, tick: u64, shape: &str) -> Vec<FormValue> {
    let empty = RigClip::default();
    let active = skin.motion.active.as_deref().unwrap_or("");
    let clip = skin.motion.current().unwrap_or(&empty);
    let k = key_at(clip, joint as u16, tick);
    let mut rows = vec![
        field("motion-name", "Clip name", active),
        field(
            "motion-angle",
            "Rotation / degrees",
            format!("{:.3}", k.value.radians.to_degrees()),
        ),
        field(
            "motion-offset",
            "Joint offset / px",
            fields::point(k.value.offset),
        ),
        field("motion-scale", "Scale", fields::point(k.value.scale)),
        field("motion-ease", "Ease", format!("{:?}", k.ease)),
    ];
    if skin.shapes.iter().any(|s| s.name == shape) {
        rows.push(field("name", "Morph target", shape));
        rows.push(field(
            "motion-shape",
            "Weight or empty",
            clip.weight(shape, u64::from(k.at_ms))
                .map_or_else(String::new, |v| format!("{v:.3}")),
        ));
    }
    rows.extend([
        field("motion-duration", "Duration / ms", clip.duration_ms),
        field("motion-loop", "Loop", clip.looping),
        field("motion-clip", "Active clip", active),
        field(
            "",
            "Clips",
            skin.motion
                .clips
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
        ),
    ]);
    rows
}

pub(super) struct Drag {
    to_bind: art::Transform,
    anchor: art::Point,
    start: f32,
    pub delta: f32,
    base: f32,
}
impl Drag {
    pub fn begin(
        art: &view::Artwork,
        id: u64,
        joint: usize,
        at: art::Point,
        tick: u64,
    ) -> Result<Self> {
        let state = art.skins.get(&id).ok_or("Select a visible skeleton")?;
        let j = state
            .rig
            .joints
            .get(joint)
            .ok_or("Select a visible joint")?;
        let mut t = j.rest;
        if let Some(i) = j.parent {
            t = t.then(state.pose.world[usize::from(i)]);
        }
        let draw = art
            .draws
            .iter()
            .find(|d| d.id == id)
            .ok_or("No skinned drawing")?;
        let to_bind = t
            .then(draw.transform)
            .inverse()
            .ok_or("Joint transform has no inverse")?;
        let key = state
            .rig
            .motion
            .current()
            .map_or_else(JointDelta::default, |clip| {
                key_at(clip, joint as u16, tick).value
            });
        let [x, y] = difference(to_bind.map(at), key.offset);
        if x.hypot(y) < 1e-4 {
            return Err("Start the rotation away from the joint center".into());
        }
        Ok(Self {
            to_bind,
            anchor: key.offset,
            start: y.atan2(x),
            base: key.radians,
            delta: 0.,
        })
    }
    pub fn update(&mut self, at: art::Point) {
        let [x, y] = difference(self.to_bind.map(at), self.anchor);
        if x.hypot(y) > 1e-4 {
            let angle = y.atan2(x) - self.start;
            self.delta = angle.sin().atan2(angle.cos());
        }
    }
    pub fn degrees(&self) -> String {
        (self.base + self.delta).to_degrees().to_string()
    }
}
pub(super) fn marks(clip: &RigClip, j: u16, shape: &str) -> Vec<atelier_ui::PoseMark> {
    let mark = |ms: u32, shape| atelier_ui::PoseMark {
        tick: (i64::from(ms) * 60 + 500) / 1000,
        shape,
        cue: false,
    };
    let joints = clip
        .joints
        .get(&j)
        .into_iter()
        .flatten()
        .map(|key| mark(key.at_ms, false));
    let morphs = clip
        .morphs
        .get(shape)
        .into_iter()
        .flatten()
        .map(|key| mark(key.at_ms, true));
    joints
        .chain(morphs)
        .chain(clip.cues.iter().map(|c| atelier_ui::PoseMark {
            cue: true,
            ..mark(c.at_ms, false)
        }))
        .collect()
}

/// Show the closest earlier and later authored poses on the selected track.
/// Use separate actor IDs and keep guides attached to the current actor.
pub(super) fn neighbors(
    art: &mut view::Artwork,
    library: &view::Mounted,
    actor: &view::Actor,
    clip: Option<&RigClip>,
    joint: u16,
    ms: u64,
) -> Result<()> {
    let Some(clip) = clip else {
        return Ok(());
    };
    let d = u64::from(clip.duration_ms);
    let t = if clip.looping { ms % d } else { ms.min(d) };
    let mut marks = BTreeSet::new();
    if let Some(track) = clip.joints.get(&joint) {
        marks.extend(track.iter().map(|k| u64::from(k.at_ms)));
    }
    for row in clip.morphs.values() {
        marks.extend(row.iter().map(|k| u64::from(k.at_ms)));
    }
    if marks.is_empty() {
        return Ok(());
    }
    let earlier = marks.range(..t).next_back().copied().or_else(|| {
        if clip.looping {
            marks.last().copied()
        } else {
            None
        }
    });
    let later = marks.range(t + 1..).next().copied().or_else(|| {
        if clip.looping {
            marks.first().copied()
        } else {
            None
        }
    });
    let mut shown = BTreeSet::from([t]);
    for (i, time, color) in [
        (1, earlier, [0.12, 0.79, 1., 0.31]),
        (2, later, [1., 0.27, 0.2, 0.27]),
    ] {
        let Some(frame) = time.filter(|key| shown.insert(*key)) else {
            continue;
        };
        let mut ghost = actor.clone();
        ghost.base += i * library.part_count() as u64;
        ghost.plane = -1;
        for look in ghost.layers.values_mut() {
            look.joints.clear();
        }
        let first = art.draws.len();
        library.play(art, &ghost, "default", frame)?;
        for d in &mut art.draws[first..] {
            d.material.lights = 0;
            for (v, c) in d.material.tint.iter_mut().zip(color) {
                *v *= c;
            }
        }
    }
    Ok(())
}
