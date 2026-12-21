//! Runtime animation adapters. Pose search and physical overrides produce
//! the same glTF playback and node data consumed by XRack's scene runtime.
mod body;
mod cloth;
pub use cloth::{CapsuleContact, ClothPanel};
mod locomotion;
pub use body::*;
pub use locomotion::*;
mod solver;
use crate::{
    presentation::Position,
    transform::{GlobalTransform, decompose},
};
pub use solver::*;
use std::io;
use xrack_ecs::{Entity, World};
use xrack_runtime::scene3d::{
    MeshAnimationLayer, MeshAnimationNodeOverride, MeshPlayback, Transform3D, Vector3D,
};

/// Feature vectors can include trajectory, velocity and foot positions in
/// character space. An exact search is useful for small, curated libraries.
#[derive(Clone)]
pub struct MotionSample<const N: usize> {
    pub play: MeshPlayback,
    pub features: [f64; N],
    pub contacts: u8,
}
pub fn closest<'a, const N: usize>(
    library: &'a [MotionSample<N>],
    desired: [f64; N],
    weights: [f64; N],
    planted: u8,
    continuing: &str,
    switch_cost: f64,
) -> Option<&'a MeshPlayback> {
    if !switch_cost.is_finite()
        || switch_cost < 0.
        || !weights.iter().all(|v| v.is_finite() && *v >= 0.)
    {
        return None;
    }
    library
        .iter()
        .filter(|s| {
            s.contacts & planted == planted
                && !s.play.clip.is_empty()
                && s.play.time.is_finite()
                && s.play.time >= 0.
        })
        .filter_map(|v| {
            let d = (0..N)
                .map(|i| weights[i] * (desired[i] - v.features[i]).powi(2))
                .sum::<f64>()
                + if continuing.is_empty() || v.play.clip == continuing {
                    0.
                } else {
                    switch_cost
                };
            d.is_finite().then_some((d, &v.play))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, p)| p)
}

/// Cumulative translation warp. Subtract consecutive samples when feeding a
/// character controller. A zero derivative at both ends avoids an impulse.
pub fn align_root(sample: Position, clip_end: Position, contact: Position, phase: f64) -> Position {
    let t = phase.clamp(0., 1.);
    std::array::from_fn(|i| sample[i] + (contact[i] - clip_end[i]) * t * t * (3. - 2. * t))
}
/// Map an independently simulated rigid body back into its animated parent
/// joint's frame. Blend toward zero for recovery from a physical pose.
pub struct BoneBinding {
    pub node: String,
    pub entity: Entity,
    pub bone_to_body: Transform3D,
}
impl BoneBinding {
    pub fn sample(
        &self,
        w: &World,
        parent_world: Transform3D,
        weight: f64,
    ) -> Option<MeshAnimationNodeOverride> {
        let body = w.get::<GlobalTransform>(self.entity)?.current;
        let local = self.bone_to_body.then(body).then(parent_world.inverse()?);
        let (rotation, _) = decompose(local)?;
        let p = local.origin();
        MeshAnimationNodeOverride::new(
            &self.node,
            Some(Vector3D::new(p.x, p.y, p.z)),
            Some(rotation),
            None,
            weight,
        )
    }
}
#[derive(Clone)]
pub struct Expression {
    pub node: String,
    pub clip: String,
    pub start: f64,
    pub duration: f64,
    pub fade: f64,
    pub gain: f64,
}
impl Expression {
    /// Add a time-local expression or phoneme to an existing animation blend.
    pub fn sample(&self, time: f64) -> Option<MeshAnimationLayer> {
        let t = time - self.start;
        if ![self.duration, self.fade, t].iter().all(|v| v.is_finite())
            || t < 0.
            || t >= self.duration
            || self.fade < 0.
            || self.node.is_empty()
        {
            return None;
        }
        let envelope = if self.fade == 0. {
            1.
        } else {
            (t.min(self.duration - t) / self.fade).min(1.)
        };
        MeshAnimationLayer::new(
            MeshPlayback {
                clip: self.clip.clone(),
                time: t,
                looping: false,
            },
            self.node.clone(),
            self.gain * envelope,
            "additive",
        )
    }
}

fn valid(p: Position) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() < 1e12)
}
fn sub(a: Position, b: Position) -> Position {
    std::array::from_fn(|i| a[i] - b[i])
}
fn norm(v: Position) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}
/// Distance constraints on a strand or cloth grid. Endpoints with zero
/// inverse mass are pinned. External anchors may move between fixed steps.
#[derive(Clone)]
pub struct Fabric {
    points: Vec<Position>,
    previous: Vec<Position>,
    weights: Vec<f64>,
    links: Vec<(usize, usize, f64)>,
}
impl Fabric {
    pub fn new(points: Vec<Position>, weights: Vec<f64>, links: &[[usize; 2]]) -> io::Result<Self> {
        let bad = || io::Error::new(io::ErrorKind::InvalidInput, "invalid distance constraints");
        if points.is_empty()
            || points.len() != weights.len()
            || !points.iter().copied().all(valid)
            || !weights
                .iter()
                .all(|v| v.is_finite() && (0.0..=1e6).contains(v))
        {
            return Err(bad());
        }
        let mut spans = Vec::with_capacity(links.len());
        for &[a, b] in links {
            let dist = norm(sub(
                *points.get(a).ok_or_else(bad)?,
                *points.get(b).ok_or_else(bad)?,
            ));
            if dist < 1e-9 {
                return Err(bad());
            }
            spans.push((a, b, dist));
        }
        Ok(Self {
            previous: points.clone(),
            points,
            weights,
            links: spans,
        })
    }
    pub fn points(&self) -> &[Position] {
        &self.points
    }
    pub fn anchor(&mut self, i: usize, p: Position) -> bool {
        if self.weights.get(i) != Some(&0.) || !valid(p) {
            return false;
        }
        self.points[i] = p;
        self.previous[i] = p;
        true
    }
    pub fn step(&mut self, dt: f64, acceleration: Position, iterations: u8, floor: f64) -> bool {
        if !(dt > 0. && dt <= 0.1 && valid(acceleration) && floor.is_finite() && iterations > 0) {
            return false;
        }
        for (i, p) in self.points.iter_mut().enumerate() {
            if self.weights[i] == 0. {
                continue;
            }
            let before = *p;
            for j in 0..3 {
                p[j] += (before[j] - self.previous[i][j]) * 0.986 + acceleration[j] * dt * dt;
            }
            self.previous[i] = before;
        }
        for _ in 0..iterations {
            for &(a, b, rest) in &self.links {
                let dir = sub(self.points[b], self.points[a]);
                let len = norm(dir);
                let sum = self.weights[a] + self.weights[b];
                if len < 1e-12 || sum == 0. {
                    continue;
                }
                for (j, d) in dir.into_iter().enumerate() {
                    let pull = d * ((len - rest) / len);
                    self.points[a][j] += pull * (self.weights[a] / sum);
                    self.points[b][j] -= pull * (self.weights[b] / sum);
                }
            }
            for (p, w) in self.points.iter_mut().zip(&self.weights) {
                if *w != 0. {
                    p[1] = p[1].max(floor)
                }
            }
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pose_cost_contact_constraint_and_warp() {
        let clip = |name: &str, contacts, x| MotionSample {
            play: MeshPlayback {
                clip: name.into(),
                time: 0.,
                looping: true,
            },
            features: [x],
            contacts,
        };
        let lib = [clip("Walk", 1, 0.5), clip("Run", 2, 1.)];
        assert_eq!(closest(&lib, [1.], [1.], 1, "", 0.).unwrap().clip, "Walk");
        assert_eq!(closest(&lib, [1.], [1.], 0, "", 0.).unwrap().clip, "Run");
        assert_eq!(align_root([1.; 3], [1.; 3], [4.; 3], 1.), [4.; 3]);
        let face = Expression {
            node: "Head".into(),
            clip: "Smile".into(),
            start: 2.,
            duration: 1.,
            fade: 0.2,
            gain: 0.8,
        };
        assert!(face.sample(2.2).is_some() && face.sample(3.).is_none());
    }
    #[test]
    fn pinned_strand_settles_and_tracks_anchor() -> io::Result<()> {
        let mut f = Fabric::new(
            vec![[0., 3., 0.], [1., 3., 0.], [2., 3., 0.]],
            vec![0., 1., 1.],
            &[[0, 1], [1, 2]],
        )?;
        assert!(f.anchor(0, [0., 2., 0.]));
        for _ in 0..600 {
            assert!(f.step(0.016, [0., -9.81, 0.], 6, 0.));
        }
        assert_eq!(f.points[0], [0., 2., 0.]);
        assert!(f.points[2][1] < 0.05);
        assert!((norm(sub(f.points[0], f.points[1])) - 1.).abs() < 0.005);
        Ok(())
    }
}
