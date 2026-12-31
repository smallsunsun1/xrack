//! Author joint deltas in bind space. An atlas keeps these curves alongside
//! each mesh so a time sample, a rewind and a saved pose use one definition.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ease {
    Hold,
    #[default]
    Linear,
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionKey<T> {
    pub at_ms: u32,
    pub value: T,
    /// Interpolation for the segment leaving this key.
    pub ease: Ease,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JointDelta {
    pub offset: Point,
    pub radians: f32,
    pub scale: Point,
}
impl Default for JointDelta {
    fn default() -> Self {
        Self {
            offset: [0.; 2],
            radians: 0.,
            scale: [1.; 2],
        }
    }
}
impl JointDelta {
    fn valid(self) -> bool {
        valid(self.offset)
            && self.radians.is_finite()
            && self.radians.abs() <= 1e6
            && self
                .scale
                .into_iter()
                .all(|s| (0.0001..=10_000.).contains(&s))
    }
    pub fn transform(self) -> Transform {
        Transform::trs(self.offset, self.radians, self.scale)
    }
    fn interpolate(self, other: Self, t: f32) -> Self {
        let a = other.radians - self.radians;
        let mix = |p: Point, q: Point| add(p, mul(sub(q, p), t));
        Self {
            offset: mix(self.offset, other.offset),
            scale: mix(self.scale, other.scale),
            radians: self.radians + crate::math2d::angle_delta(a) * t,
        }
    }
    fn additive(self, other: Self, t: f32) -> Self {
        let amount = Self::default().interpolate(other, t);
        Self {
            offset: add(self.offset, amount.offset),
            radians: self.radians + amount.radians,
            scale: std::array::from_fn(|i| self.scale[i] * amount.scale[i]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RigClip {
    pub cues: Vec<Cue>,
    pub duration_ms: u32,
    pub looping: bool,
    pub joints: BTreeMap<u16, Vec<MotionKey<JointDelta>>>,
    pub morphs: BTreeMap<String, Vec<MotionKey<f32>>>,
}
impl Default for RigClip {
    fn default() -> Self {
        Self {
            duration_ms: 1000,
            cues: vec![],
            looping: true,
            joints: BTreeMap::new(),
            morphs: BTreeMap::new(),
        }
    }
}

fn sample<T: Copy>(
    keys: &[MotionKey<T>],
    time: u64,
    period: u32,
    looping: bool,
    mix: impl FnOnce(T, T, f32) -> T,
) -> Option<T> {
    let first = keys.first()?;
    let last = keys.last()?;
    if keys.len() == 1 || period == 0 {
        return Some(first.value);
    }
    let period = u64::from(period);
    let t = if looping {
        time % period
    } else {
        time.min(period)
    };
    let i = keys.partition_point(|key| u64::from(key.at_ms) <= t);
    let (left, right, span, passed) = if i == 0 || i == keys.len() {
        if !looping {
            return Some(if i == 0 { first.value } else { last.value });
        }
        let start = u64::from(last.at_ms);
        let end = period + u64::from(first.at_ms);
        (
            last,
            first,
            end.checked_sub(start)?,
            (if i == 0 { t + period } else { t }).checked_sub(start)?,
        )
    } else {
        let (a, b) = (&keys[i - 1], &keys[i]);
        (
            a,
            b,
            u64::from(b.at_ms.checked_sub(a.at_ms)?),
            t.checked_sub(u64::from(a.at_ms))?,
        )
    };
    if passed == 0 || span == 0 {
        return Some(left.value);
    }
    let x = (passed as f64 / span as f64).clamp(0., 1.) as f32;
    let f = match left.ease {
        Ease::Hold => 0.,
        Ease::Linear => x,
        Ease::Smooth => x * x * (3. - 2. * x),
    };
    Some(mix(left.value, right.value, f))
}
impl RigClip {
    pub fn joint(&self, index: u16, time_ms: u64) -> Option<JointDelta> {
        sample(
            self.joints.get(&index)?,
            time_ms,
            self.duration_ms,
            self.looping,
            JointDelta::interpolate,
        )
    }
    pub fn weight(&self, name: &str, time_ms: u64) -> Option<f32> {
        sample(
            self.morphs.get(name)?,
            time_ms,
            self.duration_ms,
            self.looping,
            |a, b, t| a + (b - a) * t,
        )
    }
    /// Replace a key at its exact time, preserving strict track order.
    pub fn put<T>(keys: &mut Vec<MotionKey<T>>, key: MotionKey<T>) {
        match keys.binary_search_by_key(&key.at_ms, |v| v.at_ms) {
            Ok(i) => keys[i] = key,
            Err(i) => keys.insert(i, key),
        }
    }
    pub fn validate(&self, skin: &Skin) -> Result<()> {
        fn ordered<T>(keys: &[MotionKey<T>], end: u32) -> bool {
            keys.last().is_some_and(|k| k.at_ms <= end)
                && keys.windows(2).all(|p| p[0].at_ms < p[1].at_ms)
        }
        require(self.duration_ms > 0, "A rig clip needs a positive duration")?;
        require(
            self.cues.len() <= 65536
                && self.cues.windows(2).all(|ab| ab[0].at_ms <= ab[1].at_ms)
                && self.cues.iter().all(|c| {
                    c.at_ms < self.duration_ms
                        && !c.name.trim().is_empty()
                        && c.name.len() <= 256
                        && c.joint.is_none_or(|j| (j as usize) < skin.joints.len())
                }),
            "Invalid cue name, time, order or joint",
        )?;

        for (&i, keys) in &self.joints {
            require(
                usize::from(i) < skin.joints.len()
                    && ordered(keys, self.duration_ms)
                    && keys.iter().all(|k| k.value.valid()),
                "Invalid rig animation track",
            )?;
        }
        for (name, keys) in &self.morphs {
            require(
                skin.shapes.iter().any(|s| s.name == *name)
                    && ordered(keys, self.duration_ms)
                    && keys.iter().all(|k| (-4.0..=4.).contains(&k.value)),
                "Invalid morph animation track",
            )?;
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MotionBank {
    pub constraints: Vec<Constraint>,
    pub springs: Vec<Spring>,
    pub graph: MotionGraph,
    pub active: Option<String>,
    pub clips: BTreeMap<String, RigClip>,
}
impl MotionBank {
    pub fn current(&self) -> Option<&RigClip> {
        self.clips.get(self.active.as_ref()?)
    }
    pub(crate) fn validate(&self, skin: &Skin) -> Result<()> {
        self.graph.validate(self)?;
        require(
            self.graph
                .overlays
                .iter()
                .all(|v| usize::from(v.root) < skin.joints.len())
                && self
                    .graph
                    .regions
                    .values()
                    .all(|r| r.root.is_none_or(|id| usize::from(id) < skin.joints.len())),
            "Joint mask root is missing",
        )?;
        skin.validate_constraints()?;
        require(
            self.active
                .as_ref()
                .is_none_or(|key| self.clips.contains_key(key)),
            "Missing active rig clip",
        )?;
        for (name, clip) in &self.clips {
            require(
                !name.trim().is_empty() && name.len() <= 128,
                "Invalid rig clip name",
            )?;
            clip.validate(skin)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MixMode {
    /// Blend all tracks, including the bind pose for missing keys.
    CrossFade,
    /// Replace only the authored tracks.
    Override,
    Additive,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionLayer {
    pub clip: String,
    pub time_ms: u64,
    pub weight: f32,
    /// A joint mask selects this entire branch and excludes global morphs.
    pub root: Option<u16>,
    pub mode: MixMode,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigPlayback {
    pub enabled: bool,
    /// The authored active clip is used if this is unset.
    pub clip: Option<String>,
    pub time_ms: Option<u64>,
    pub weight: f32,
    pub layers: Vec<MotionLayer>,
}
impl Default for RigPlayback {
    fn default() -> Self {
        Self {
            enabled: true,
            clip: None,
            time_ms: None,
            weight: 1.,
            layers: vec![],
        }
    }
}

pub struct SampledRig {
    pub deltas: Vec<JointDelta>,
    pub shapes: BTreeMap<String, f32>,
}
impl SampledRig {
    fn mix(&mut self, skin: &Skin, layer: &MotionLayer) -> Result<()> {
        let clip = skin
            .motion
            .clips
            .get(&layer.clip)
            .ok_or("Rig clip not found")?;
        require(
            (0.0..=1.).contains(&layer.weight)
                && layer
                    .root
                    .is_none_or(|i| usize::from(i) < skin.joints.len()),
            "Invalid rig layer weight or mask",
        )?;
        let mut mask = vec![false; skin.joints.len()];
        for (i, j) in skin.joints.iter().enumerate() {
            let enabled = layer.root.is_none_or(|r| {
                usize::from(r) == i
                    || j.parent
                        .is_some_and(|p| mask.get(usize::from(p)).copied().unwrap_or(false))
            });
            mask[i] = enabled;
            if !enabled {
                continue;
            }
            let target = clip.joint(i as u16, layer.time_ms);
            if target.is_none() && layer.mode != MixMode::CrossFade {
                continue;
            }
            let from = self.deltas[i];
            let to = target.unwrap_or_default();
            let value = if layer.mode == MixMode::Additive {
                from.additive(to, layer.weight)
            } else {
                from.interpolate(to, layer.weight)
            };
            require(value.valid(), "Rig blending produced an invalid transform")?;
            self.deltas[i] = value;
        }
        if layer.root.is_none() {
            for shape in &skin.shapes {
                let to = clip.weight(&shape.name, layer.time_ms);
                if to.is_none() && layer.mode != MixMode::CrossFade {
                    continue;
                }
                let from = self.shapes.get(&shape.name).copied().unwrap_or(0.);
                let delta = if layer.mode == MixMode::Additive {
                    to.unwrap_or_default()
                } else {
                    to.unwrap_or_default() - from
                };
                let f = from + delta * layer.weight;
                require(f.is_finite(), "Invalid animated morph")?;
                self.shapes.insert(shape.name.clone(), f.clamp(-4., 4.));
            }
        }
        Ok(())
    }
}
impl Skin {
    pub fn animate(&self, play: &RigPlayback, ms: u64) -> Result<SampledRig> {
        let mut sample = SampledRig {
            deltas: vec![JointDelta::default(); self.joints.len()],
            shapes: BTreeMap::new(),
        };
        if !play.enabled {
            return Ok(sample);
        }

        if let Some(layer) = self.base_layer(play, ms) {
            sample.mix(self, &layer)?;
        }
        for layer in &play.layers {
            sample.mix(self, layer)?;
        }
        Ok(sample)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerMix {
    pub layer: MotionLayer,
    /// A masked-out joint and an unwritten track are distinct from a weight
    /// of zero. Cross-fades can write the bind pose on an unwritten track.
    pub masked: bool,
    pub keyed: bool,
    /// Surviving coefficient after later non-additive blends.
    pub contribution: f32,
}
impl Skin {
    fn base_layer(&self, play: &RigPlayback, ms: u64) -> Option<MotionLayer> {
        Some(MotionLayer {
            clip: play.clip.as_ref().or(self.motion.active.as_ref())?.clone(),
            time_ms: play.time_ms.unwrap_or(ms),
            weight: play.weight,
            root: None,
            mode: MixMode::Override,
        })
    }
    /// Inspect coefficients for one joint, in sampling order. Additive
    /// layers contribute on top of the mix, so the sum can exceed one.
    pub fn joint_mix(&self, play: &RigPlayback, ms: u64, joint: u16) -> Result<Vec<LayerMix>> {
        require(usize::from(joint) < self.joints.len(), "Unknown joint")?;
        if !play.enabled {
            return Ok(Vec::new());
        }
        let mut rows = Vec::new();
        let mut remaining = 1.;
        for layer in self
            .base_layer(play, ms)
            .into_iter()
            .chain(play.layers.iter().cloned())
            .rev()
        {
            require(
                (0.0..=1.).contains(&layer.weight)
                    && layer
                        .root
                        .is_none_or(|i| usize::from(i) < self.joints.len()),
                "Invalid rig layer weight or mask",
            )?;
            let clip = self
                .motion
                .clips
                .get(&layer.clip)
                .ok_or("Missing motion clip")?;
            let keyed = clip.joint(joint, layer.time_ms).is_some();
            let masked = layer.root.is_some_and(|root| !self.in_branch(root, joint));
            let writes = !masked && (keyed || layer.mode == MixMode::CrossFade);
            let contribution = if writes { remaining * layer.weight } else { 0. };
            if writes && layer.mode != MixMode::Additive {
                remaining *= 1. - layer.weight;
            }
            rows.push(LayerMix {
                layer,
                masked,
                keyed,
                contribution,
            });
        }
        rows.reverse();
        Ok(rows)
    }
    pub fn in_branch(&self, root: u16, mut joint: u16) -> bool {
        for _ in 0..self.joints.len() {
            if joint == root {
                return true;
            }
            let Some(parent) = self.joints.get(usize::from(joint)).and_then(|v| v.parent) else {
                return false;
            };
            joint = parent;
        }
        false
    }
}
