//! Immutable attack data uses authored animation frames, not simulation ticks.
//! Convert mesh samples to portable centimetre keys before entering the ECS.
use super::geometry::{Point, lerp};
use std::io;
use xrack_ecs::{Component, Reflect};
use xrack_runtime::{
    MeshAsset3D,
    native::game_catalog::{AttackSpec, WeaponKey},
};

#[derive(Clone, Default, Debug, Reflect)]
pub struct Sample {
    pub frame: u32,
    pub grip: [i32; 3],
    pub tip: [i32; 3],
    pub root: [i32; 2],
}
impl From<&WeaponKey> for Sample {
    fn from(k: &WeaponKey) -> Self {
        Self {
            frame: k.frame,
            grip: k.grip,
            tip: k.tip,
            root: k.root,
        }
    }
}

#[derive(Clone, Default, Debug, Reflect)]
pub struct Strike {
    pub slot: u32,
    pub clip: String,
    pub socket: String,
    pub motion_root: String,
    pub fps: u32,
    pub hit_frame: u32,
    pub hit_end: u32,
    pub radius_cm: u32,
    pub stagger_ms: u32,
    pub combo_open: u32,
    pub combo_close: u32,
    pub combo_next: String,
    pub samples: Vec<Sample>,
}

#[derive(Clone, Default, Debug, Component, Reflect)]
pub struct AttackSet {
    pub tracks: Vec<Strike>,
}

impl AttackSet {
    pub fn get(&self, slot: u32) -> Option<&Strike> {
        self.tracks.iter().find(|track| track.slot == slot)
    }
    pub fn validate(&self) -> io::Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        for a in &self.tracks {
            if a.slot as usize >= crate::abilities::MAX_SLOTS
                || !seen.insert(a.slot)
                || !a.definition().valid()
            {
                return Err(io::Error::other(format!(
                    "Invalid attack track for slot {}",
                    a.slot
                )));
            }
        }
        Ok(())
    }
}

/// A socket defines a segment from the weapon grip to the tip, in metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeaponPose {
    pub grip: Point,
    pub tip: Point,
    pub root: [f64; 2],
}

impl Strike {
    pub fn from_spec(slot: u32, s: &AttackSpec) -> Self {
        let combo = s.combo.clone().unwrap_or_default();
        Self {
            slot,
            clip: s.clip.clone(),
            socket: s.socket.clone(),
            motion_root: s.motion_root.clone(),
            fps: s.fps,
            hit_frame: s.hit_frame,
            hit_end: s.hit_end,
            radius_cm: s.radius_cm,
            stagger_ms: s.stagger.0,
            combo_open: combo.open,
            combo_close: combo.close,
            combo_next: combo.next,
            samples: s.samples.iter().map(Sample::from).collect(),
        }
    }
    pub fn definition(&self) -> AttackSpec {
        use xrack_runtime::native::game_catalog::{ComboWindow, Millis};
        AttackSpec {
            clip: self.clip.clone(),
            socket: self.socket.clone(),
            motion_root: self.motion_root.clone(),
            fps: self.fps,
            hit_frame: self.hit_frame,
            hit_end: self.hit_end,
            radius_cm: self.radius_cm,
            stagger: Millis(self.stagger_ms),
            combo: (!self.combo_next.is_empty()).then(|| ComboWindow {
                open: self.combo_open,
                close: self.combo_close,
                next: self.combo_next.clone(),
            }),
            samples: self
                .samples
                .iter()
                .map(|k| WeaponKey {
                    frame: k.frame,
                    grip: k.grip,
                    tip: k.tip,
                    root: k.root,
                })
                .collect(),
        }
    }
    pub fn last_frame(&self) -> u32 {
        self.samples.last().map_or(0, |k| k.frame)
    }
    pub fn sample(&self, frame: f64) -> Option<WeaponPose> {
        if !frame.is_finite() || self.samples.len() < 2 {
            return None;
        }
        let i = self
            .samples
            .partition_point(|k| f64::from(k.frame) <= frame)
            .clamp(1, self.samples.len() - 1);
        let (a, b) = (&self.samples[i - 1], &self.samples[i]);
        if b.frame <= a.frame {
            return None;
        }
        let t = ((frame - f64::from(a.frame)) / f64::from(b.frame - a.frame)).clamp(0., 1.);
        let m = |v: i32| f64::from(v) * 0.01;
        Some(WeaponPose {
            grip: lerp(a.grip.map(m), b.grip.map(m), t),
            tip: lerp(a.tip.map(m), b.tip.map(m), t),
            root: lerp(a.root.map(m), b.root.map(m), t),
        })
    }

    /// Sample the glTF node's local -Z axis in asset space. Subtract the
    /// animated root's horizontal displacement to avoid applying it twice.
    /// The caller can serialize the returned keys in a kit or reuse them
    /// in a headless build without retaining a renderer or glTF handle.
    pub fn bake_socket(
        &mut self,
        mesh: &MeshAsset3D,
        root: Option<&str>,
        length_cm: u32,
    ) -> io::Result<()> {
        let duration = mesh.animation_duration(&self.clip);
        if !(1..=240).contains(&self.fps)
            || !(1..=10_000).contains(&length_cm)
            || !(duration > 0. && duration <= 10.)
        {
            return Err(io::Error::other(
                "Invalid weapon clip, sample rate or length",
            ));
        }
        let end = (duration * f64::from(self.fps)).ceil() as u32;
        let intervals = end.min(63);
        let mut samples = Vec::new();
        let mut origin = None;
        let cm = |n: f64| (100. * n).round() as i32;
        for i in 0..=intervals {
            let frame = (i * end + intervals / 2) / intervals;
            let time = (f64::from(frame) / f64::from(self.fps)).min(duration);
            let grip = mesh.animation_node(&self.clip, time, &self.socket);
            if !grip.valid() {
                return Err(io::Error::other(format!("Missing socket {}", self.socket)));
            }
            let delta = if let Some(name) = root {
                let n = mesh.animation_node(&self.clip, time, name);
                if !n.valid() {
                    return Err(io::Error::other(format!("Missing motion root {name}")));
                }
                let start = origin.get_or_insert(n.origin);
                [n.origin.x - start.x, n.origin.z - start.z]
            } else {
                [0., 0.]
            };
            let pos = [
                grip.origin.x - delta[0],
                grip.origin.y,
                grip.origin.z - delta[1],
            ];
            let axis = [grip.axis_z.x, grip.axis_z.y, grip.axis_z.z];
            let norm = axis[0].hypot(axis[1]).hypot(axis[2]);
            if !norm.is_finite() || norm <= 1e-9 || !pos.iter().all(|v| v.is_finite()) {
                return Err(io::Error::other("Invalid socket axes"));
            }
            let tip: [f64; 3] =
                std::array::from_fn(|j| pos[j] - axis[j] * f64::from(length_cm) * 0.01 / norm);
            samples.push(Sample {
                frame,
                grip: pos.map(cm),
                tip: tip.map(cm),
                root: delta.map(cm),
            });
        }
        let mut staged = self.clone();
        staged.samples = samples;
        staged.motion_root = root.unwrap_or_default().to_owned();
        if !staged.definition().valid() {
            return Err(io::Error::other("Invalid attack markers for sampled clip"));
        }
        *self = staged;
        Ok(())
    }
}
